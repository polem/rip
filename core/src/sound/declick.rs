//! Clicks found by a small convolutional network trained on records with clicks added (`tools/declick/train.py`),
//! and filled by linear prediction from both sides. The same, trained on crackle (`tools/decrackle/train.py`),
//! finds the crackle left after it.

use std::f64::consts::TAU;

/// Linear prediction's order: enough to whiten music, cheap per sample.
const ORDER: usize = 16;

// The detector's shape, as `train.py` has it.
const WIDE: usize = 255;
const NARROW: usize = 31;
const FLOOR: f32 = 1e-5;
const DILATIONS: [usize; 5] = [1, 2, 4, 8, 16];
/// Samples a logit reads, centred on the one it answers.
const RECEPTIVE: usize = WIDE + 7 + 4 * (1 + 2 + 4 + 8 + 16);
const LEFT: usize = RECEPTIVE / 2;
/// Samples per run of the detector, overlapping by `RECEPTIVE - 1`.
const WINDOW: usize = 4096;
const LOGITS: usize = WINDOW - RECEPTIVE + 1;

/// Samples computed together per output channel, kept in registers.
const TILE: usize = 16;
/// Each channel's room in a run of the detector: its front end's samples, rounded up to whole tiles, which also
/// holds every read of a layer's last tile.
const STRIDE: usize = (WINDOW - WIDE).next_multiple_of(TILE);

/// A one-dimensional convolution without padding, over channels `STRIDE` apart.
struct Conv {
    /// By block of `outputs_per_block` outputs, input, tap, then output in the block.
    weights: Vec<f32>,
    biases: Vec<f32>,
    inputs: usize,
    kernel: usize,
    dilation: usize,
}

impl Conv {
    /// From `weights` by output, input, then tap.
    fn new(
        weights: &[f32],
        biases: Vec<f32>,
        inputs: usize,
        kernel: usize,
        dilation: usize,
    ) -> Self {
        let block = Self::block(biases.len());
        let weights = (0..biases.len() / block)
            .flat_map(|o| (0..inputs).flat_map(move |c| (0..kernel).map(move |k| (o, c, k))))
            .flat_map(|(o, c, k)| {
                (0..block).map(move |b| ((o * block + b) * inputs + c) * kernel + k)
            })
            .map(|i| weights[i])
            .collect();
        Self {
            weights,
            biases,
            inputs,
            kernel,
            dilation,
        }
    }

    fn block(outputs: usize) -> usize {
        if outputs.is_multiple_of(4) { 4 } else { 1 }
    }

    /// The first `n` samples of each channel of `input` through the layer: as many less its reach.
    fn run(&self, input: &[f32], n: usize, rectify: bool) -> (Vec<f32>, usize) {
        let n = n - (self.kernel - 1) * self.dilation;
        let mut out = vec![0.0; self.biases.len() * STRIDE];
        match Self::block(self.biases.len()) {
            4 => self.tiles::<4>(input, n, rectify, &mut out),
            _ => self.tiles::<1>(input, n, rectify, &mut out),
        }
        (out, n)
    }

    /// Each sum taken in the order of a plain convolution, bias first then by input and tap, each product rounded
    /// apart: its outputs are the same to the bit.
    fn tiles<const B: usize>(&self, input: &[f32], n: usize, rectify: bool, out: &mut [f32]) {
        let input = input.as_chunks::<STRIDE>().0;
        let per_block = self.inputs * self.kernel * B;
        let blocks = (out
            .as_chunks_mut::<STRIDE>()
            .0
            .as_chunks_mut::<B>()
            .0
            .iter_mut())
        .zip(self.weights.chunks_exact(per_block))
        .zip(self.biases.as_chunks::<B>().0);
        for ((out, weights), biases) in blocks {
            let weights = weights.as_chunks::<B>().0;
            for t in (0..n).step_by(TILE) {
                let mut sums = [[0f32; TILE]; B];
                for b in 0..B {
                    sums[b] = [biases[b]; TILE];
                }
                for c in 0..self.inputs {
                    for k in 0..self.kernel {
                        let x: &[f32; TILE] =
                            input[c][t + k * self.dilation..].first_chunk().unwrap();
                        let w = &weights[c * self.kernel + k];
                        for b in 0..B {
                            for i in 0..TILE {
                                sums[b][i] += w[b] * x[i];
                            }
                        }
                    }
                }
                for b in 0..B {
                    let out: &mut [f32; TILE] = out[b][t..].first_chunk_mut().unwrap();
                    for i in 0..TILE {
                        out[i] = if rectify {
                            sums[b][i].max(0.0)
                        } else {
                            sums[b][i]
                        };
                    }
                }
            }
        }
    }
}

/// Per-sample click logits, positive for a click, of one channel at 44.1 or 48 kHz.
struct Detector {
    /// Rectified but for the last.
    layers: Vec<Conv>,
}

impl Detector {
    fn new(weights: &[u8], channels: usize) -> Self {
        let mut weights = (weights.as_chunks().0.iter()).map(|b| f32::from_le_bytes(*b));
        let mut layer = |inputs: usize, outputs: usize, kernel: usize, dilation: usize| {
            let taps: Vec<f32> = weights.by_ref().take(outputs * inputs * kernel).collect();
            let biases = weights.by_ref().take(outputs).collect();
            Conv::new(&taps, biases, inputs, kernel, dilation)
        };
        let mut layers = vec![layer(2, channels, 7, 1)];
        layers.extend(DILATIONS.map(|d| layer(channels, channels, 5, d)));
        layers.push(layer(channels, 1, 1, 1));
        assert!(
            weights.next().is_none(),
            "the detector's weights fit its shape"
        );
        Self { layers }
    }

    /// The logits of samples `LEFT..LEFT + LOGITS` of `x`, `WINDOW` long.
    fn run(&self, x: &[f32]) -> Vec<f32> {
        let (mut h, mut n) = features(x);
        for (i, layer) in self.layers.iter().enumerate() {
            (h, n) = layer.run(&h, n, i + 1 < self.layers.len());
        }
        h.truncate(n);
        h
    }
}

/// The detector's two inputs of `x`, `STRIDE` apart, each sample's step and the level about it relative to the
/// level around, and how many samples they have.
fn features(x: &[f32]) -> (Vec<f32>, usize) {
    let steps: Vec<f32> = x.windows(2).map(|w| w[1] - w[0]).collect();
    let mut energy = vec![0f64];
    for step in &steps {
        energy.push(energy.last().unwrap() + f64::from(step * step));
    }
    let sum = |from: usize, n: usize| (energy[from + n] - energy[from]) as f32;
    let squash = |h: f32| h / (1.0 + h.abs() / 16.0);
    let crop = (WIDE - NARROW) / 2;
    let n = steps.len() + 1 - WIDE;
    let mut h = vec![0.0; 2 * STRIDE];
    let (step, level) = h.split_at_mut(STRIDE);
    for i in 0..n {
        let narrow = sum(i + crop, NARROW);
        // The level around a sample but not of it: a click must not hide in its own loudness.
        let around = sum(i, crop) + sum(i + crop + NARROW, WIDE - crop - NARROW);
        let background = (around / (WIDE - NARROW) as f32 + FLOOR * FLOOR).sqrt();
        step[i] = squash(steps[i + WIDE / 2] / background);
        level[i] = squash((narrow / NARROW as f32 + FLOOR * FLOOR).sqrt() / background);
    }
    (h, n)
}

#[derive(Clone, Copy)]
enum Span {
    Quiet,
    /// From the detected sample `start` to `last`, the latest flagged.
    Click {
        start: usize,
        last: usize,
    },
    /// Flagged for longer than a click: a transient of the music.
    Long {
        start: usize,
        last: usize,
    },
}

/// A detector and what it repairs.
pub(super) struct Model {
    pub(super) weights: &'static [u8],
    pub(super) channels: usize,
    /// The logit a flag needs.
    pub(super) threshold: f32,
    /// The longest click flagged: its repair has `MARGIN` more on each side.
    pub(super) seconds: f64,
    /// Flags this close are one click: repaired apart, the first's fill would be predicted from the second.
    pub(super) hold: usize,
    /// Crackle: fills are predicted from the take as it was, never from earlier fills, and kept even when louder
    /// than it, since crackle sits on the music rather than above it.
    pub(super) crackle: bool,
}

pub(super) const CLICKS: Model = Model {
    weights: include_bytes!("declick.bin"),
    channels: 8,
    threshold: 0.0,
    seconds: 0.002,
    hold: 8,
    crackle: false,
};

/// Crackle under the clicks: impulses up to 0.5 ms repaired, `sensitivity` from 0 to 1 lowering the logit they need
/// from 6 to 1.
pub(super) fn crackle(sensitivity: f32) -> Model {
    Model {
        weights: include_bytes!("decrackle.bin"),
        channels: 16,
        threshold: 6.0 - 5.0 * sensitivity.clamp(0.0, 1.0),
        seconds: 0.0005 - (2 * MARGIN + 1) as f64 / 48_000.0,
        hold: 2,
        crackle: true,
    }
}

/// Frames are decimated by pair averages to the detector's rate, and detected from the take as it was: repairs are
/// never judged.
pub(super) struct Declicker {
    /// Frames per detected sample.
    factor: usize,
    /// Longest click, in detected samples.
    gap: usize,
    threshold: f32,
    hold: usize,
    crackle: bool,
    /// Frames fitting the predictor: 10 ms.
    context: usize,
    /// Filtered frames from the absolute frame `start`, as if the track had always been at its first one.
    frames: Vec<[f32; 2]>,
    /// The same frames unrepaired.
    take: Vec<[f32; 2]>,
    start: usize,
    emitted: usize,
    end: Option<usize>,
    /// Decimated frames from the absolute sample `first`.
    samples: Vec<[f32; 2]>,
    first: usize,
    detected: usize,
    spans: [Span; 2],
    detector: Detector,
    pub(super) clicks: usize,
}

/// A detected click is widened by this many detected samples on each side.
pub(super) const MARGIN: usize = 2;

impl Declicker {
    pub(super) fn new(rate: f64, model: &Model) -> Self {
        let factor = (rate / 48_000.0).round().max(1.0) as usize;
        let context = ((rate / 100.0) as usize).max(ORDER);
        Self {
            factor,
            gap: (model.seconds * rate) as usize / factor,
            threshold: model.threshold,
            hold: model.hold,
            crackle: model.crackle,
            context,
            frames: Vec::new(),
            take: Vec::new(),
            start: 0,
            emitted: 0,
            end: None,
            samples: Vec::new(),
            first: 0,
            detected: 0,
            spans: [Span::Quiet; 2],
            detector: Detector::new(model.weights, model.channels),
            clicks: 0,
        }
    }

    pub(super) fn push(&mut self, frames: &[[f32; 2]], out: &mut Vec<[f32; 2]>) {
        let Some(&first) = frames.first() else {
            return;
        };
        if self.frames.is_empty() && self.emitted == 0 {
            let padding = LEFT.max(self.context.div_ceil(self.factor)) + MARGIN;
            self.frames = vec![first; padding * self.factor];
            self.take.clone_from(&self.frames);
            self.emitted = self.frames.len();
            self.detected = padding;
        }
        self.frames.extend(frames);
        self.take.extend(frames);
        let have = (self.start + self.frames.len()) / self.factor;
        for j in self.first + self.samples.len()..have {
            let group = &self.frames[j * self.factor - self.start..][..self.factor];
            let sum = group
                .iter()
                .fold([0.0; 2], |s, f| [s[0] + f[0], s[1] + f[1]]);
            self.samples.push(sum.map(|s| s / self.factor as f32));
        }
        let windows = (self.first + self.samples.len() + LEFT + LOGITS)
            .saturating_sub(self.detected + WINDOW)
            / LOGITS;
        let logits = |c: usize| {
            (0..windows)
                .map(|w| {
                    let from = self.detected + w * LOGITS - LEFT - self.first;
                    let window = &self.samples[from..from + WINDOW];
                    (self.detector).run(&window.iter().map(|s| s[c]).collect::<Vec<_>>())
                })
                .collect::<Vec<_>>()
        };
        let logits = match windows {
            0 => [Vec::new(), Vec::new()],
            _ => std::thread::scope(|scope| {
                let right = scope.spawn(|| logits(1));
                [logits(0), right.join().unwrap()]
            }),
        };
        for w in 0..windows {
            for (c, logits) in logits.iter().enumerate() {
                for (i, &logit) in logits[w].iter().enumerate() {
                    self.decide(c, self.detected + i, logit > self.threshold);
                }
            }
            self.detected += LOGITS;
        }
        let settled = (self.spans.iter())
            .map(|span| match span {
                Span::Click { start, .. } => *start,
                _ => self.detected,
            })
            .min()
            .unwrap()
            .saturating_sub(MARGIN)
            * self.factor;
        let until = settled.min(self.end.unwrap_or(usize::MAX));
        if until > self.emitted {
            out.extend_from_slice(&self.frames[self.emitted - self.start..until - self.start]);
            self.emitted = until;
        }
        let keep = self.emitted - self.context;
        if keep > self.start + 4 * self.context {
            self.frames.drain(..keep - self.start);
            self.take.drain(..keep - self.start);
            self.start = keep;
        }
        let keep = self.detected - LEFT;
        if keep > self.first + 4 * WINDOW {
            self.samples.drain(..keep - self.first);
            self.first = keep;
        }
    }

    pub(super) fn finish(&mut self, out: &mut Vec<[f32; 2]>) {
        if let Some(&last) = self.frames.last() {
            self.end = Some(self.start + self.frames.len());
            let padding = (WINDOW + self.gap + 2 * MARGIN) * self.factor;
            self.push(&vec![last; padding], out);
        }
    }

    /// A click goes on through dips up to `hold` long: a plateau's middle looks quieter than its edges.
    fn decide(&mut self, c: usize, i: usize, click: bool) {
        self.spans[c] = match (self.spans[c], click) {
            (Span::Quiet, true) => Span::Click { start: i, last: i },
            (Span::Click { start, .. } | Span::Long { start, .. }, true)
                if i - start > self.gap =>
            {
                Span::Long { start, last: i }
            }
            (Span::Click { start, .. }, true) => Span::Click { start, last: i },
            (Span::Click { start, last }, false) if i - last > self.hold => {
                let from = (start - MARGIN) * self.factor;
                let to = (last + MARGIN + 1) * self.factor - 1;
                if self.repair(c, from, to) {
                    self.clicks += 1;
                }
                Span::Quiet
            }
            (Span::Long { last, .. }, false) if i - last > self.hold => Span::Quiet,
            (span, _) => span,
        };
    }

    /// Fills absolute frames `from..=to` by predicting forward from before them and backward from after,
    /// cross-faded, unless the fill would be louder than a click: a worse guess than the click itself.
    fn repair(&mut self, c: usize, from: usize, to: usize) -> bool {
        let (from, to) = (from - self.start, to - self.start);
        let source = if self.crackle {
            &self.take
        } else {
            &self.frames
        };
        let a = fit(&source[from - self.context..from], c);
        let mut forward = Vec::with_capacity(to + 1 - from);
        for i in from..=to {
            let past = |k: usize| match i - k {
                j if j < from => source[j][c],
                j => forward[j - from],
            };
            forward.push((1..=ORDER).map(|k| a[k - 1] * past(k)).sum::<f32>());
        }
        let mut backward = vec![0.0; to + 1 - from];
        for i in (from..=to).rev() {
            let future = |k: usize| match i + k {
                j if j > to => source[j][c],
                j => backward[j - from],
            };
            backward[i - from] = (1..=ORDER).map(|k| a[k - 1] * future(k)).sum::<f32>();
        }
        let length = (to + 2 - from) as f32;
        let fill: Vec<f32> = (forward.into_iter().zip(backward).enumerate())
            .map(|(i, (f, b))| {
                let w = (i + 1) as f32 / length;
                (1.0 - w) * f + w * b
            })
            .collect();
        let peak =
            |samples: &mut dyn Iterator<Item = f32>| samples.fold(0f32, |p, x| p.max(x.abs()));
        if !self.crackle
            && peak(&mut fill.iter().copied()) > peak(&mut source[from..=to].iter().map(|f| f[c]))
        {
            return false;
        }
        for (frame, x) in self.frames[from..=to].iter_mut().zip(fill) {
            frame[c] = x;
        }
        true
    }
}

/// The predictor of channel `c` of `frames`, by Levinson-Durbin on their autocorrelation.
fn fit(frames: &[[f32; 2]], c: usize) -> [f32; ORDER] {
    // A Hann window: the edges of a plain one blur the predictor of tonal music.
    let x: Vec<f64> = (frames.iter().enumerate())
        .map(|(i, f)| {
            f64::from(f[c])
                * (TAU * (i as f64 + 0.5) / frames.len() as f64)
                    .cos()
                    .mul_add(-0.5, 0.5)
        })
        .collect();
    let mut r: Vec<f64> = (0..=ORDER)
        .map(|lag| x.iter().zip(&x[lag..]).map(|(a, b)| a * b).sum())
        .collect();
    if r[0] == 0.0 {
        return [0.0; ORDER];
    }
    let mut a = [0.0f64; ORDER];
    // A little white noise keeps the recursion stable on pure tones.
    r[0] *= 1.0 + 1e-9;
    let mut error = r[0];
    for i in 0..ORDER {
        let k = (r[i + 1] - (0..i).map(|j| a[j] * r[i - j]).sum::<f64>()) / error;
        let previous = a;
        a[i] = k;
        for j in 0..i {
            a[j] = previous[j] - k * previous[i - 1 - j];
        }
        error *= 1.0 - k * k;
    }
    a.map(|a| a as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The detector as first written, a plain convolution per layer over a vector per channel.
    fn plain(model: &Model, x: &[f32]) -> Vec<f32> {
        let mut weights = (model.weights.as_chunks().0.iter()).map(|b| f32::from_le_bytes(*b));
        let (h, n) = features(x);
        let mut h: Vec<Vec<f32>> = h.chunks(STRIDE).map(|c| c[..n].to_vec()).collect();
        let c = model.channels;
        let shapes = [(2, c, 7, 1)]
            .into_iter()
            .chain(DILATIONS.map(|d| (c, c, 5, d)));
        for (inputs, outputs, kernel, dilation) in shapes.chain([(c, 1, 1, 1)]) {
            let w: Vec<f32> = weights.by_ref().take(outputs * inputs * kernel).collect();
            let n = h[0].len() - (kernel - 1) * dilation;
            h = (weights.by_ref().take(outputs).enumerate())
                .map(|(o, bias)| {
                    let mut out = vec![bias; n];
                    for (c, x) in h.iter().enumerate() {
                        for k in 0..kernel {
                            let w = w[(o * inputs + c) * kernel + k];
                            for (y, x) in out.iter_mut().zip(&x[k * dilation..]) {
                                *y += w * x;
                            }
                        }
                    }
                    if outputs > 1 {
                        out.iter_mut().for_each(|x| *x = x.max(0.0));
                    }
                    out
                })
                .collect();
        }
        h.pop().unwrap()
    }

    #[test]
    fn the_tiled_detectors_give_the_plain_convolutions_logits_to_the_bit() {
        let mut seed = 1u32;
        let x: Vec<f32> = (0..WINDOW)
            .map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let click = if i % 997 == 0 { 0.5 } else { 0.0 };
                0.3 * (i as f32 * 0.05).sin()
                    + 0.01 * (seed as i32 as f32 / i32::MAX as f32)
                    + click
            })
            .collect();
        for model in [CLICKS, crackle(0.5)] {
            let logits = Detector::new(model.weights, model.channels).run(&x);
            assert_eq!(logits.len(), LOGITS);
            assert_eq!(logits, plain(&model, &x));
        }
    }
}
