"""Trains the click detector of core/src/sound/declick.rs, whose weights are core/src/sound/declick.bin.

    python3 -I -m venv venv && venv/bin/pip install torch numpy scipy soundfile
    venv/bin/python -I tools/declick/train.py take.wav core/src/sound/declick.bin 6

The last argument is the logit a click needs, taken off the weights. Training is kept beside them (`.pt`) and reused,
to choose it again from the validation figures without training anew.

The take is a clean 96 kHz record, decimated by pair averages as the app does at 88.2 kHz and above, or resampled to
44.1 kHz. Clicks and crackle are added to its excerpts and to synthetic tones, kicks, basses and hi-hats. The excerpts
the app's default is decided on (30 s at 120, 400 and 700 s) are held out; 200 and 500 s validate.
"""

import sys

import numpy as np
import soundfile as sf
import torch
import torch.nn.functional as F
from scipy.signal import resample_poly

rng = np.random.default_rng(7)
torch.manual_seed(7)
WIDE, NARROW, FLOOR = 255, 31, 1e-5
DILATIONS = (1, 2, 4, 8, 16)
RECEPTIVE = 1 + (WIDE - 1) + 6 + 4 * sum(DILATIONS) + 1
LEFT = 1 + WIDE // 2 + 3 + 2 * sum(DILATIONS)
assert LEFT == RECEPTIVE // 2  # As core/src/sound/declick.rs takes it.
OUT = 2048
HELD_OUT = [(115, 155), (395, 435), (695, 735)]
VALIDATION = [(200, 230), (500, 530)]
DEVICE = "mps" if torch.backends.mps.is_available() else "cpu"


class Detector(torch.nn.Module):
    """Per-sample click logits from samples, `RECEPTIVE - 1` fewer: the first answers sample `LEFT`."""

    def __init__(self, channels=8):
        super().__init__()
        self.convs = torch.nn.ModuleList(
            [torch.nn.Conv1d(2, channels, 7)]
            + [torch.nn.Conv1d(channels, channels, 5, dilation=d) for d in DILATIONS]
        )
        self.out = torch.nn.Conv1d(channels, 1, 1)

    def forward(self, x):
        d = x[:, :, 1:] - x[:, :, :-1]
        energy = d * d
        crop = (WIDE - NARROW) // 2
        # The level around a sample but not of it: a click must not hide in its own loudness.
        ring = torch.ones(1, 1, WIDE, device=x.device)
        ring[:, :, crop : crop + NARROW] = 0
        around = F.conv1d(energy, ring)
        narrow = F.conv1d(energy, torch.ones(1, 1, NARROW, device=x.device))[:, :, crop : crop + around.shape[2]]
        background = torch.sqrt(around / (WIDE - NARROW) + FLOOR**2)
        d = d[:, :, WIDE // 2 : WIDE // 2 + around.shape[2]]
        h = torch.cat([d / background, torch.sqrt(narrow / NARROW + FLOOR**2) / background], 1)
        h = h / (1 + h.abs() / 16)  # Clicks in silence stand 10⁵ times above it: squashed, they stay trainable.
        for conv in self.convs:
            h = F.relu(conv(h))
        return self.out(h)


def take_excerpts(path):
    take, rate = sf.read(path, dtype="float32")
    assert rate == 96000
    allowed = np.ones(len(take) // 96000 + 1, bool)
    for a, b in HELD_OUT + VALIDATION:
        allowed[a:b] = False
    return take.T, allowed


def real(take, allowed, n, rate):
    """`n` samples of one channel of the take at `rate`, from seconds allowed."""
    span = n * 2 if rate == 48000 else (n + 64) * 320 // 147 + 1
    while True:
        start = rng.integers(0, take.shape[1] - span)
        if allowed[start // 96000] and allowed[(start + span) // 96000]:
            break
    x = take[rng.integers(2), start : start + span]
    x = x.reshape(-1, 2).mean(1) if rate == 48000 else resample_poly(x, 147, 320)[32 : 32 + n]
    return x.astype(np.float64)


def noise(n, cubed=False):
    w = rng.standard_normal(n)
    return w**3 / 4 if cubed else w


def synthetic(n, rate):
    t = np.arange(n) / rate
    x = np.zeros(n)
    if rng.random() < 0.6:
        for _ in range(rng.integers(1, 5)):
            hz = np.exp(rng.uniform(np.log(30), np.log(6000)))
            x += rng.uniform(0.02, 0.5) * np.sin(2 * np.pi * hz * t + rng.uniform(0, 7))
    beat = int(rate * 60 / rng.uniform(100, 140))
    if rng.random() < 0.5:  # kicks
        since = (np.arange(n) + rng.integers(beat)) % beat / rate
        x += rng.uniform(0.2, 0.8) * np.exp(-since / 0.08) * np.sin(2 * np.pi * (50 + 100 * np.exp(-since / 0.02)) * since)
    if rng.random() < 0.6:  # hi-hats or snares, white or spiky, every sixteenth or eighth
        period = beat // rng.choice([2, 4])
        since = (np.arange(n) + rng.integers(period)) % period / rate
        hat = noise(n, rng.random() < 0.5) * np.exp(-since / rng.uniform(0.005, 0.08))
        if rng.random() < 0.5:
            hat = np.diff(hat, prepend=0)
        x += rng.uniform(0.05, 1.2) * hat
    if rng.random() < 0.3:
        x += rng.uniform(0.001, 0.05) * np.cumsum(noise(n)) / np.sqrt(rate)
    x += 10 ** rng.uniform(-5, -3) * noise(n)
    return x * rng.uniform(0.1, 1.0)


def click(rate):
    width = int(np.exp(rng.uniform(0, np.log(rate * 1e-3))))
    pulse = rng.standard_normal(width) * np.hanning(width + 2)[1:-1]
    shape = rng.random()
    if shape < 0.3:  # a step, decaying or not
        pulse = rng.choice([-1, 1]) * np.exp(-np.arange(width) / rng.uniform(1, 4 * width))
    elif shape < 0.45:  # a burst of crackle
        pulse = np.hanning(width + 2)[1:-1] * np.sin(2 * np.pi * rng.uniform(2000, 0.4 * rate) * np.arange(width) / rate + rng.uniform(0, 7))
    elif shape < 0.7:
        pulse = np.abs(pulse) * rng.choice([-1, 1])
    if rng.random() < 0.5:  # the stylus ringing after the impulse
        tail = np.arange(int(rate * rng.uniform(2e-4, 1.5e-3))) / rate
        ring = np.exp(-tail / rng.uniform(5e-5, 5e-4)) * np.sin(2 * np.pi * rng.uniform(1000, 9000) * tail)
        pulse = np.concatenate([pulse, rng.uniform(0.2, 1) * np.abs(pulse).max() * ring])
    return pulse / np.abs(pulse).max()


def inject(x, rate, least=4):
    """Adds clicks and crackle to `x` in place, and returns their per-sample labels."""
    y = np.zeros(len(x))
    starts = []
    if rng.random() < 0.3:  # crackle: a burst of small clicks
        at = rng.integers(len(x))
        starts = sorted(at + rng.integers(0, int(rate * 0.06), rng.integers(3, 12)))
    else:
        starts = list(rng.integers(0, len(x), rng.integers(0, 4)))
    for at in starts:
        c = click(rate)[: max(len(x) - at, 0)]
        loud = np.flatnonzero(np.abs(c) > 0.05)
        if len(loud) == 0:
            continue
        around = x[max(at - 128, 0) : at + 128]
        level = np.sqrt(np.mean(np.diff(around) ** 2)) if len(around) > 1 else 0
        # Only clicks standing out of the music's high frequencies: quieter ones are masked by it.
        peak = min(max(level * np.exp(rng.uniform(np.log(least), np.log(100))), 3e-4), 0.9)
        x[at : at + len(c)] += peak * c
        # A sample either side too: which of two samples a step belongs to is not for the detector to guess.
        y[max(at + loud[0] - 1, 0) : at + min(loud[-1] + 2, int(rate * 2e-3))] = 1
    return y


def batch(take, allowed, size):
    xs, ys = [], []
    n = OUT + RECEPTIVE - 1
    for _ in range(size):
        rate = rng.choice([44100, 48000])
        x = real(take, allowed, n, rate) if rng.random() < 0.6 else synthetic(n, rate)
        if rng.random() < 0.15:  # a pure tone, as clean as a test's
            x = rng.uniform(0.05, 0.6) * np.sin(2 * np.pi * rng.uniform(100, 3000) * np.arange(n) / rate)
        y = inject(x, rate) if rng.random() < 0.8 else np.zeros(n)
        xs.append(x)
        ys.append(y[LEFT : LEFT + OUT])
    return torch.tensor(np.array(xs), dtype=torch.float32)[:, None], torch.tensor(np.array(ys), dtype=torch.float32)[:, None]


def spans(flags):
    edges = np.flatnonzero(np.diff(np.concatenate([[0], flags.astype(int), [0]])))
    return edges.reshape(-1, 2)


def logits(model, x):
    with torch.no_grad():
        out = model(torch.tensor(x, dtype=torch.float32, device=DEVICE)[None, None])[0, 0].cpu().numpy()
    return np.concatenate([np.full(LEFT, -99.0), out, np.full(len(x) - LEFT - len(out), -99.0)])


def validate(model, take, biases):
    """Per bias, click recall and precision on the validation seconds with clicks added, and spans flagged per
    minute without: the take's own clicks among them."""
    runs = []
    for a, b in VALIDATION:
        for channel in range(2):
            x = take[channel, a * 96000 : b * 96000].reshape(-1, 2).mean(1).astype(np.float64)
            clean = logits(model, x)
            y = np.concatenate([inject(piece, 48000, least=10) for piece in x.reshape(-1, 48000)])
            runs.append((clean, logits(model, x), y))
    minutes = sum(b - a for a, b in VALIDATION) * 2 / 60
    for bias in biases:
        found = total = true = flagged = clean = 0
        for clean_logits, clicked_logits, y in runs:
            clean += len(spans(clean_logits > bias))
            truth, found_spans = spans(y > 0), spans(clicked_logits > bias)
            flags = clicked_logits > bias
            total += len(truth)
            found += sum(flags[max(s - 2, 0) : e + 2].any() for s, e in truth)
            flagged += len(found_spans)
            true += sum(y[max(s - 2, 0) : e + 2].any() for s, e in found_spans)
        print(f"bias {bias}: recall {found / total:.3f}, precision {true / max(flagged, 1):.3f}, clean music {clean / minutes:.1f} spans/min")


def train(model, take, allowed):
    steps = 24000
    optimiser = torch.optim.Adam(model.parameters(), 3e-3)
    schedule = torch.optim.lr_scheduler.OneCycleLR(optimiser, 3e-3, total_steps=steps)
    for step in range(steps):
        x, y = batch(take, allowed, 64)
        loss = F.binary_cross_entropy_with_logits(model(x.to(DEVICE)), y.to(DEVICE))
        optimiser.zero_grad()
        loss.backward()
        torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
        optimiser.step()
        schedule.step()
        if step % 1000 == 999:
            print(step + 1, f"loss {loss.item():.4f}", flush=True)


def main():
    take, allowed = take_excerpts(sys.argv[1])
    model = Detector().to(DEVICE)
    state = sys.argv[2] + ".pt"
    try:
        model.load_state_dict(torch.load(state))
    except FileNotFoundError:
        train(model, take, allowed)
        torch.save(model.state_dict(), state)
    model.eval()
    validate(model, take, [0.0, 2.0, 4.0, 6.0, 8.0, 10.0])
    # Each convolution's weights then biases, as little-endian f32, the threshold taken off the last bias.
    weights = torch.cat([p.detach().cpu().flatten() for conv in [*model.convs, model.out] for p in (conv.weight, conv.bias)])
    weights[-1] -= float(sys.argv[3])
    weights.numpy().astype("<f4").tofile(sys.argv[2])


if __name__ == "__main__":
    main()

