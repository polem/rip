//! Clicks found by a small convolutional network trained on records with clicks added (`tools/declick/train.py`),
//! and filled by linear prediction from both sides.

use std::f64::consts::TAU;

/// Linear prediction's order: enough to whiten music, cheap per sample.
const ORDER: usize = 16;

// The detector's shape, as `train.py` has it.
const WIDE: usize = 255;
const NARROW: usize = 31;
const FLOOR: f32 = 1e-5;
const DILATIONS: [usize; 5] = [1, 2, 4, 8, 16];
const CHANNELS: usize = 8;
/// Samples a logit reads, centred on the one it answers.
const RECEPTIVE: usize = WIDE + 7 + 4 * (1 + 2 + 4 + 8 + 16);
const LEFT: usize = RECEPTIVE / 2;
/// Samples per run of the detector, overlapping by `RECEPTIVE - 1`.
const WINDOW: usize = 4096;
const LOGITS: usize = WINDOW - RECEPTIVE + 1;

/// A one-dimensional convolution without padding.
struct Conv {
    /// By output, input, then tap.
    weights: Vec<f32>,
    biases: Vec<f32>,
    inputs: usize,
    kernel: usize,
    dilation: usize,
}

impl Conv {
    fn run(&self, input: &[Vec<f32>]) -> Vec<Vec<f32>> {
        let n = input[0].len() - (self.kernel - 1) * self.dilation;
        (self.biases.iter().enumerate())
            .map(|(o, &bias)| {
                let mut out = vec![bias; n];
                for (c, x) in input.iter().enumerate() {
                    for k in 0..self.kernel {
                        let w = self.weights[(o * self.inputs + c) * self.kernel + k];
                        for (y, x) in out.iter_mut().zip(&x[k * self.dilation..]) {
                            *y += w * x;
                        }
                    }
                }
                out
            })
            .collect()
    }
}

/// Per-sample click logits, positive for a click, of one channel at 44.1 or 48 kHz.
struct Detector {
    /// Rectified but for the last.
    layers: Vec<Conv>,
}

impl Detector {
    fn new() -> Self {
        let mut weights = (include_bytes!("declick.bin").chunks_exact(4))
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()));
        let mut layer = |inputs: usize, outputs: usize, kernel: usize, dilation: usize| Conv {
            weights: weights.by_ref().take(outputs * inputs * kernel).collect(),
            biases: weights.by_ref().take(outputs).collect(),
            inputs,
            kernel,
            dilation,
        };
        let mut layers = vec![layer(2, CHANNELS, 7, 1)];
        layers.extend(DILATIONS.map(|d| layer(CHANNELS, CHANNELS, 5, d)));
        layers.push(layer(CHANNELS, 1, 1, 1));
        assert!(
            weights.next().is_none(),
            "the detector's weights fit its shape"
        );
        Self { layers }
    }

    /// The logits of samples `LEFT..LEFT + LOGITS` of `x`, `WINDOW` long.
    fn run(&self, x: &[f32]) -> Vec<f32> {
        let steps: Vec<f32> = x.windows(2).map(|w| w[1] - w[0]).collect();
        let mut energy = vec![0f64];
        for step in &steps {
            energy.push(energy.last().unwrap() + f64::from(step * step));
        }
        let sum = |from: usize, n: usize| (energy[from + n] - energy[from]) as f32;
        let squash = |h: f32| h / (1.0 + h.abs() / 16.0);
        let crop = (WIDE - NARROW) / 2;
        let mut h = vec![Vec::new(), Vec::new()];
        for i in 0..steps.len() + 1 - WIDE {
            let narrow = sum(i + crop, NARROW);
            // The level around a sample but not of it: a click must not hide in its own loudness.
            let around = sum(i, crop) + sum(i + crop + NARROW, WIDE - crop - NARROW);
            let background = (around / (WIDE - NARROW) as f32 + FLOOR * FLOOR).sqrt();
            h[0].push(squash(steps[i + WIDE / 2] / background));
            h[1].push(squash(
                (narrow / NARROW as f32 + FLOOR * FLOOR).sqrt() / background,
            ));
        }
        for (i, layer) in self.layers.iter().enumerate() {
            h = layer.run(&h);
            if i + 1 < self.layers.len() {
                h.iter_mut().flatten().for_each(|x| *x = x.max(0.0));
            }
        }
        h.pop().unwrap()
    }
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

/// Frames are decimated by pair averages to the detector's rate, and detected from the take as it was: repairs are
/// never judged.
pub(super) struct Declicker {
    /// Frames per detected sample.
    factor: usize,
    /// Longest click, in detected samples: 2 ms.
    gap: usize,
    /// Frames fitting the predictor: 10 ms.
    context: usize,
    /// Filtered frames from the absolute frame `start`, as if the track had always been at its first one.
    frames: Vec<[f32; 2]>,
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
const MARGIN: usize = 2;
/// Flags this close are one click: repaired apart, the first's fill would be predicted from the second.
const HOLD: usize = 8;

impl Declicker {
    pub(super) fn new(rate: f64) -> Self {
        let factor = (rate / 48_000.0).round().max(1.0) as usize;
        let context = ((rate / 100.0) as usize).max(ORDER);
        Self {
            factor,
            gap: (rate / 500.0) as usize / factor,
            context,
            frames: Vec::new(),
            start: 0,
            emitted: 0,
            end: None,
            samples: Vec::new(),
            first: 0,
            detected: 0,
            spans: [Span::Quiet; 2],
            detector: Detector::new(),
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
            self.emitted = self.frames.len();
            self.detected = padding;
        }
        self.frames.extend(frames);
        let have = (self.start + self.frames.len()) / self.factor;
        for j in self.first + self.samples.len()..have {
            let group = &self.frames[j * self.factor - self.start..][..self.factor];
            let sum = group
                .iter()
                .fold([0.0; 2], |s, f| [s[0] + f[0], s[1] + f[1]]);
            self.samples.push(sum.map(|s| s / self.factor as f32));
        }
        while self.first + self.samples.len() >= self.detected - LEFT + WINDOW {
            let from = self.detected - LEFT - self.first;
            let window = &self.samples[from..from + WINDOW];
            let logits = [0, 1].map(|c| {
                self.detector
                    .run(&window.iter().map(|s| s[c]).collect::<Vec<_>>())
            });
            for (c, logits) in logits.iter().enumerate() {
                for (i, &logit) in logits.iter().enumerate() {
                    self.decide(c, self.detected + i, logit > 0.0);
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

    /// A click goes on through dips up to `HOLD` long: a plateau's middle looks quieter than its edges.
    fn decide(&mut self, c: usize, i: usize, click: bool) {
        self.spans[c] = match (self.spans[c], click) {
            (Span::Quiet, true) => Span::Click { start: i, last: i },
            (Span::Click { start, .. } | Span::Long { start, .. }, true)
                if i - start > self.gap =>
            {
                Span::Long { start, last: i }
            }
            (Span::Click { start, .. }, true) => Span::Click { start, last: i },
            (Span::Click { start, last }, false) if i - last > HOLD => {
                let from = (start - MARGIN) * self.factor;
                let to = (last + MARGIN + 1) * self.factor - 1;
                if self.repair(c, from, to) {
                    self.clicks += 1;
                }
                Span::Quiet
            }
            (Span::Long { last, .. }, false) if i - last > HOLD => Span::Quiet,
            (span, _) => span,
        };
    }

    /// Fills absolute frames `from..=to` by predicting forward from before them and backward from after,
    /// cross-faded, unless the fill would be louder than the click: a worse guess than the click itself.
    fn repair(&mut self, c: usize, from: usize, to: usize) -> bool {
        let (from, to) = (from - self.start, to - self.start);
        let a = self.fit(c, from);
        let mut forward = Vec::with_capacity(to + 1 - from);
        for i in from..=to {
            let past = |k: usize| match i - k {
                j if j < from => self.frames[j][c],
                j => forward[j - from],
            };
            forward.push((1..=ORDER).map(|k| a[k - 1] * past(k)).sum::<f32>());
        }
        let mut backward = vec![0.0; to + 1 - from];
        for i in (from..=to).rev() {
            let future = |k: usize| match i + k {
                j if j > to => self.frames[j][c],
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
        if peak(&mut fill.iter().copied()) > peak(&mut self.frames[from..=to].iter().map(|f| f[c]))
        {
            return false;
        }
        for (frame, x) in self.frames[from..=to].iter_mut().zip(fill) {
            frame[c] = x;
        }
        true
    }

    /// The predictor of the `context` frames before `at`, by Levinson-Durbin on their autocorrelation.
    fn fit(&self, c: usize, at: usize) -> [f32; ORDER] {
        let frames = &self.frames[at - self.context..at];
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
}
