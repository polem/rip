"""Trains the crackle detector of core/src/sound/declick.rs's `crackle`, whose weights are core/src/sound/decrackle.bin.

    venv/bin/python -I tools/decrackle/train.py take.wav core/src/sound/decrackle.bin

The detector is declick's (`tools/declick/train.py`), trained on dense low crackle instead: impulses of 20 to 500 µs at
5 to 200 a second, some in bursts, 6 to 25 dB above the music's highs, added to the take's excerpts and to synthetic
music. The logits are exported raw: the app's sensitivity sets the threshold. The take's lead-in, gap and lead-out
are surface noise with genuine crackle: never trained on, they show what is found there.
"""

import sys
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "declick"))
import train as declick  # noqa: E402
from train import DEVICE, LEFT, OUT, RECEPTIVE, Detector, logits, real, spans, synthetic, take_excerpts  # noqa: E402

rng = declick.rng
SURFACE = [(0.5, 3.5), (542, 543), (905, 960)]
# Below this, an impulse's steps hide in the music's: it is neither asked for nor held against the detector.
VISIBLE = 9
CHANNELS = 16


def impulse(rate):
    width = max(1, int(np.exp(rng.uniform(np.log(rate * 2e-5), np.log(rate * 5e-4)))))
    window = np.hanning(width + 2)[1:-1]
    shape = rng.random()
    if shape < 0.3:
        pulse = rng.standard_normal(width) * window
    elif shape < 0.6:
        pulse = window * rng.choice([-1, 1])
    elif shape < 0.8:
        pulse = rng.choice([-1, 1]) * np.exp(-np.arange(width) / rng.uniform(0.5, width))
    else:
        pulse = window * np.sin(2 * np.pi * rng.uniform(3000, 0.45 * rate) * np.arange(width) / rate + rng.uniform(0, 7))
    if rng.random() < 0.3:  # the stylus ringing after it
        tail = np.arange(int(rate * rng.uniform(5e-5, 2e-4))) / rate
        ring = np.exp(-tail / rng.uniform(2e-5, 1e-4)) * np.sin(2 * np.pi * rng.uniform(3000, 12000) * tail)
        pulse = np.concatenate([pulse, rng.uniform(0.2, 0.8) * np.abs(pulse).max() * ring])
    return pulse / np.abs(pulse).max()


def crackle(x, rate, per_second=None):
    """Adds crackle to `x` in place; returns per-sample labels (1, 0, or −1 for ignored) and each impulse's
    (start, end, dB above the highs, visible)."""
    level = np.sqrt(np.convolve(np.diff(x, prepend=x[0]) ** 2, np.ones(255) / 255, "same")) + 1e-6
    seconds = len(x) / rate
    per_second = per_second or np.exp(rng.uniform(np.log(5), np.log(200)))
    if rng.random() < 0.3:  # in bursts of a few within 5 ms
        centres = rng.uniform(0, len(x), rng.poisson(per_second * seconds / 4))
        starts = np.concatenate([c + rng.uniform(0, rate * 5e-3, rng.integers(2, 7)) for c in centres] or [[]])
    else:
        starts = rng.uniform(0, len(x), rng.poisson(per_second * seconds))
    y = np.zeros(len(x))
    impulses = []
    for at in np.sort(starts[starts < len(x)]).astype(int):
        c = impulse(rate)[: len(x) - at]
        db = rng.uniform(6, 25)
        c *= level[at] * 10 ** (db / 20)
        x[at : at + len(c)] += c
        loud = np.flatnonzero(np.abs(c) > 0.05 * np.abs(c).max())
        steps = np.abs(np.diff(c, prepend=0, append=0)).max()
        visible = 20 * np.log10(steps / level[at]) >= VISIBLE
        span = slice(max(at + loud[0] - 1, 0), at + loud[-1] + 2)
        y[span] = np.where(y[span] == 1, 1, 1 if visible else -1)
        impulses.append((span.start, span.stop, db, visible))
    return y, impulses


def batch(take, allowed, size):
    xs, ys = [], []
    n = OUT + RECEPTIVE - 1
    for _ in range(size):
        rate = rng.choice([44100, 48000])
        x = real(take, allowed, n, rate) if rng.random() < 0.6 else synthetic(n, rate)
        if rng.random() < 0.1:
            x = rng.uniform(0.05, 0.6) * np.sin(2 * np.pi * rng.uniform(100, 3000) * np.arange(n) / rate)
        y = crackle(x, rate)[0] if rng.random() < 0.8 else np.zeros(n)
        xs.append(x)
        ys.append(y[LEFT : LEFT + OUT])
    return torch.tensor(np.array(xs), dtype=torch.float32)[:, None], torch.tensor(np.array(ys), dtype=torch.float32)[:, None]


def train(model, take, allowed, steps):
    optimiser = torch.optim.Adam(model.parameters(), 3e-3)
    schedule = torch.optim.lr_scheduler.OneCycleLR(optimiser, 3e-3, total_steps=steps)
    for step in range(steps):
        x, y = batch(take, allowed, 64)
        x, y = x.to(DEVICE), y.to(DEVICE)
        loss = F.binary_cross_entropy_with_logits(model(x), y.clamp(min=0), weight=(y >= 0).float())
        optimiser.zero_grad()
        loss.backward()
        torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
        optimiser.step()
        schedule.step()
        if step % 1000 == 999:
            print(step + 1, f"loss {loss.item():.4f}", flush=True)


def at_48k(take, a, b, channel):
    return take[channel, int(a * 96000) : int(b * 96000)].reshape(-1, 2).mean(1).astype(np.float64)


def validate(model, take, biases):
    """Per threshold: recall of the impulses by dB above the highs, precision, spans a minute flagged in the
    validation music as it is, and a second in the take's surface noise."""
    runs, surface = [], []
    for a, b in declick.VALIDATION:
        for channel in range(2):
            x = at_48k(take, a, b, channel)
            clean = logits(model, x)
            y, impulses = crackle(x, 48000, per_second=50)
            runs.append((clean, logits(model, x), y, impulses))
    for a, b in SURFACE:
        surface += [logits(model, at_48k(take, a, b, channel)) for channel in range(2)]
    minutes = sum(b - a for a, b in declick.VALIDATION) * 2 / 60
    surface_seconds = sum(b - a for a, b in SURFACE) * 2
    bins = [(6, 12), (12, 18), (18, 25)]
    for bias in biases:
        found = np.zeros(len(bins))
        total = np.zeros(len(bins))
        true = flagged = clean = 0
        for clean_logits, crackled, y, impulses in runs:
            clean += len(spans(clean_logits > bias))
            flags = crackled > bias
            for s, e, db, _ in impulses:
                k = min(int((db - 6) // 6), 2)
                total[k] += 1
                found[k] += flags[max(s - 2, 0) : e + 2].any()
            found_spans = spans(flags)
            flagged += len(found_spans)
            true += sum((y[max(s - 2, 0) : e + 2] != 0).any() for s, e in found_spans)
        noise = sum(len(spans(s > bias)) for s in surface) / surface_seconds
        recall = ", ".join(f"{a}-{b} dB {f / t:.2f}" for (a, b), f, t in zip(bins, found, total))
        print(f"logit {bias}: recall {recall}, precision {true / max(flagged, 1):.3f}, "
              f"clean music {clean / minutes:.1f}/min, surface noise {noise:.1f}/s", flush=True)


def main():
    take, allowed = take_excerpts(sys.argv[1])
    for a, b in SURFACE:
        allowed[int(a) : int(b) + 1] = False
    model = Detector(CHANNELS).to(DEVICE)
    state = sys.argv[2] + ".pt"
    try:
        model.load_state_dict(torch.load(state))
    except FileNotFoundError:
        train(model, take, allowed, int(sys.argv[3]) if len(sys.argv) > 3 else 24000)
        torch.save(model.state_dict(), state)
    model.eval()
    validate(model, take, [0.0, 2.0, 4.0, 6.0, 8.0, 10.0, 12.0])
    weights = torch.cat([p.detach().cpu().flatten() for conv in [*model.convs, model.out] for p in (conv.weight, conv.bias)])
    weights.numpy().astype("<f4").tofile(sys.argv[2])


if __name__ == "__main__":
    main()
