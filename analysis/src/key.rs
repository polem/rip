//! Musical key, libKeyFinder's method as ported by crabsoup (radio-station):
//! low-pass and decimate to ~4.4 kHz, take Blackman-windowed 16384-point
//! spectra, read 72 semitone bands (C1–B6) through a spectral kernel, sum them
//! over the track and pick the major/minor rotation of the octave-weighted
//! tone profiles with the highest cosine similarity.
//! The same summed spectrum, read at the 72 notes shifted cent by cent, gives the tuning.

use std::f32::consts::PI;
use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

/// C1, on A440's grid.
const LOWEST_HZ: f32 = 32.703_197;
const HIGHEST_HZ: f32 = 1_975.533_2;
const FFT: usize = 16_384;
const HOP: usize = FFT / 4;
const LOWPASS_TAPS: usize = 161;
const KERNEL_STRETCH: f32 = 0.8;
const BANDS: usize = 72;

/// libKeyFinder's tone profiles (tonic first) and the weight of each of its six octaves.
const MAJOR: [f32; 12] = [
    7.239, 3.5035, 3.5845, 2.8451, 5.819, 4.5587, 2.4478, 6.9947, 3.3911, 4.5561, 4.0739, 4.4593,
];
const MINOR: [f32; 12] = [
    7.0026, 3.1436, 4.359, 5.4042, 3.6723, 4.0897, 3.9079, 6.1996, 3.6342, 2.8724, 5.3547, 3.8324,
];
const OCTAVE_WEIGHTS: [f32; 6] = [0.39997, 0.55634, 0.52497, 0.60848, 0.59898, 0.49072];

const NOTES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    /// Semitones above C.
    pub root: u8,
    pub minor: bool,
}

impl Key {
    /// Short musical name, e.g. `Am` or `F#`.
    pub fn name(self) -> String {
        format!(
            "{}{}",
            NOTES[usize::from(self.root)],
            if self.minor { "m" } else { "" }
        )
    }
}

/// The track's magnitude spectrum summed over its frames, from samples pushed as they come.
pub(crate) struct Pitch {
    factor: usize,
    /// After decimation.
    rate: f32,
    lowpass: Vec<f32>,
    /// Samples from the next decimated one's first tap on.
    pending: Vec<f32>,
    /// Decimated samples from the next frame's start on.
    decimated: Vec<f32>,
    fft: Arc<dyn Fft<f32>>,
    blackman: Vec<f32>,
    frame: Vec<Complex<f32>>,
    spectrum: Vec<f32>,
}

impl Pitch {
    pub(crate) fn new(rate: u32) -> Self {
        let factor = ((rate as f32 / 2.0 / (HIGHEST_HZ * 1.1)) as usize).max(1);
        let cutoff = HIGHEST_HZ * 1.012 / rate as f32;
        let lowpass = (0..LOWPASS_TAPS)
            .map(|i| {
                let m = i as f32 - (LOWPASS_TAPS - 1) as f32 / 2.0;
                let sinc = if m == 0.0 {
                    2.0 * cutoff
                } else {
                    (2.0 * PI * cutoff * m).sin() / (PI * m)
                };
                sinc * (0.54 - 0.46 * (2.0 * PI * i as f32 / (LOWPASS_TAPS - 1) as f32).cos())
            })
            .collect();
        let blackman = (0..FFT)
            .map(|i| {
                let x = 2.0 * PI * i as f32 / (FFT - 1) as f32;
                0.42 - 0.5 * x.cos() + 0.08 * (2.0 * x).cos()
            })
            .collect();
        Self {
            factor,
            rate: rate as f32 / factor as f32,
            lowpass,
            pending: Vec::new(),
            decimated: Vec::new(),
            fft: FftPlanner::new().plan_fft_forward(FFT),
            blackman,
            frame: vec![Complex::ZERO; FFT],
            spectrum: vec![0.0; FFT / 2],
        }
    }

    pub(crate) fn push(&mut self, mono: &[f32]) {
        self.pending.extend_from_slice(mono);
        let mut at = 0;
        while at + LOWPASS_TAPS + self.factor <= self.pending.len() {
            (self.decimated).push(dot(&self.lowpass, &self.pending[at..at + LOWPASS_TAPS]));
            at += self.factor;
        }
        self.pending.drain(..at);
        let mut frame = 0;
        while frame + FFT <= self.decimated.len() {
            for (slot, (x, w)) in
                (self.frame.iter_mut()).zip(self.decimated[frame..].iter().zip(&self.blackman))
            {
                *slot = Complex::new(x * w, 0.0);
            }
            self.fft.process(&mut self.frame);
            for (sum, c) in self.spectrum.iter_mut().zip(&self.frame) {
                *sum += c.norm();
            }
            frame += HOP;
        }
        self.decimated.drain(..frame);
    }

    pub(crate) fn key(&self) -> Option<Key> {
        let bands = self.bands();
        let energy = bands.iter().map(|b| b * b).sum::<f32>().sqrt();
        if energy < 1e-9 {
            return None;
        }
        let mut best = (
            Key {
                root: 0,
                minor: false,
            },
            f32::MIN,
        );
        for root in 0..12 {
            for (minor, profile) in [(false, &MAJOR), (true, &MINOR)] {
                let (mut dot, mut norm) = (0.0f32, 0.0f32);
                for (band, x) in bands.iter().enumerate() {
                    let p = OCTAVE_WEIGHTS[band / 12]
                        * profile[(band % 12 + 12 - usize::from(root)) % 12];
                    dot += p * x;
                    norm += p * p;
                }
                let similarity = dot / (norm.sqrt() * energy);
                if similarity > best.1 {
                    best = (Key { root, minor }, similarity);
                }
            }
        }
        Some(best.0)
    }

    /// The offset of the equal-tempered grid gathering the most energy on its notes.
    pub(crate) fn tuning_cents(&self) -> Option<f32> {
        let at = |hz: f32| {
            let bin = hz * FFT as f32 / self.rate;
            let (k, fraction) = (bin as usize, bin.fract());
            self.spectrum[k] * (1.0 - fraction) + self.spectrum[k + 1] * fraction
        };
        let (cents, energy) = (-50..=50)
            .map(|cents| {
                let shift = 2f32.powf(cents as f32 / 1200.0);
                let energy: f32 = (0..BANDS)
                    .map(|band| at(LOWEST_HZ * 2f32.powf(band as f32 / 12.0) * shift))
                    .sum();
                (cents, energy)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))?;
        (energy > 1e-6).then_some(cents as f32)
    }

    /// Energy in the 72 semitone bands, each read through its spectral kernel.
    fn bands(&self) -> [f32; BANDS] {
        let q = KERNEL_STRETCH * (2f32.powf(1.0 / 12.0) - 1.0);
        std::array::from_fn(|band| {
            let hz = LOWEST_HZ * 2f32.powf(band as f32 / 12.0);
            let centre = hz * FFT as f32 / self.rate;
            let width = (centre * q).max(1.0);
            let first = (centre - width / 2.0).ceil() as usize;
            let last = ((centre + width / 2.0).floor() as usize).max(first);
            let weights: Vec<f32> = (first..=last)
                .map(|k| 1.0 - (2.0 * PI * (k as f32 - (centre - width / 2.0)) / width).cos())
                .collect();
            let sum = weights.iter().sum::<f32>().max(1e-9);
            let energy: f32 = (weights.iter().zip(&self.spectrum[first..]))
                .map(|(w, m)| w * m)
                .sum();
            energy * hz / sum
        })
    }
}

/// Summed in eight lanes rather than in order, which the compiler can vectorise.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0.0f32; 8];
    let (a8, a_rest) = a.as_chunks::<8>();
    let (b8, b_rest) = b.as_chunks::<8>();
    for (a, b) in a8.iter().zip(b8) {
        for k in 0..8 {
            lanes[k] += a[k] * b[k];
        }
    }
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(a, b)| a * b).sum();
    lanes.iter().sum::<f32>() + rest
}
