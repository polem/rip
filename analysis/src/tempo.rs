//! Tempo and first bar, ported from crabsoup (radio-station, MIT) through dj's beat grid: a spectral-flux
//! onset envelope is autocorrelated over 60–200 BPM for a coarse tempo, folding the envelope onto nearby periods
//! refines it until the beats drift at most a fraction of a beat over the track, and the kick band folded onto
//! that period places the beats.

use std::f32::consts::PI;
use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

const BPM_MIN: f32 = 60.0;
const BPM_MAX: f32 = 200.0;
/// Tempos are counted in this octave, so a bar is always four of its beats.
const BEAT_OCTAVE: (f64, f64) = (80.0, 160.0);
const WINDOW: usize = 1024;
const HOP: usize = 256;
const KICK_HZ: f32 = 150.0;
const PHASE_BINS: usize = 64;
/// A lag 2/3 of the winner scoring this close means the winner was the dotted (3-beat) period.
const TRIPLET_RATIO: f32 = 0.7;

/// A steady tempo and where its first bar starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub bpm: f64,
    /// From the first frame pushed.
    pub downbeat_seconds: f64,
}

/// Spectral flux over the whole spectrum and over the kick band, one value a hop.
pub(crate) struct Onsets {
    rate: u32,
    fft: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex<f32>>,
    window: Vec<Complex<f32>>,
    hann: Vec<f32>,
    previous: Vec<f32>,
    kick_bins: usize,
    /// Samples not yet past the last full window.
    pending: Vec<f32>,
    flux: Vec<f32>,
    kick: Vec<f32>,
}

impl Onsets {
    pub(crate) fn new(rate: u32) -> Self {
        let fft = FftPlanner::new().plan_fft_forward(WINDOW);
        Self {
            rate,
            scratch: vec![Complex::ZERO; fft.get_inplace_scratch_len()],
            fft,
            window: vec![Complex::ZERO; WINDOW],
            hann: (0..WINDOW)
                .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / WINDOW as f32).cos())
                .collect(),
            previous: vec![0.0; WINDOW / 2],
            kick_bins: (KICK_HZ * WINDOW as f32 / rate as f32) as usize,
            pending: Vec::new(),
            flux: Vec::new(),
            kick: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, mono: &[f32]) {
        self.pending.extend_from_slice(mono);
        let mut frame = 0;
        while frame + WINDOW <= self.pending.len() {
            for ((slot, x), w) in (self.window.iter_mut())
                .zip(&self.pending[frame..])
                .zip(&self.hann)
            {
                *slot = Complex::new(x * w, 0.0);
            }
            (self.fft).process_with_scratch(&mut self.window, &mut self.scratch);
            let (mut sum, mut low) = (0.0, 0.0);
            for (k, slot) in self.window[..WINDOW / 2].iter().enumerate() {
                let magnitude = slot.norm();
                let rise = (magnitude - self.previous[k]).max(0.0);
                sum += rise;
                if (1..=self.kick_bins).contains(&k) {
                    low += rise;
                }
                self.previous[k] = magnitude;
            }
            self.flux.push(sum);
            self.kick.push(low);
            frame += HOP;
        }
        self.pending.drain(..frame);
    }

    fn tempo(&self) -> Option<f64> {
        let flux = &self.flux;
        if flux.len() < 64 {
            return None;
        }
        let fps = f64::from(self.rate) / HOP as f64;
        let mut coarse = fps * 60.0 / beat_lag(flux, fps as f32)? as f64;
        while coarse < BEAT_OCTAVE.0 {
            coarse *= 2.0;
        }
        while coarse >= BEAT_OCTAVE.1 {
            coarse /= 2.0;
        }
        Some(refine_tempo(flux, fps, coarse))
    }

    pub(crate) fn grid(&self) -> Option<Grid> {
        let bpm = self.tempo()?;
        let kick = &self.kick;
        let fps = f64::from(self.rate) / HOP as f64;
        let period = fps * 60.0 / bpm;
        let (_, first) = fold(kick, period);
        let beats = (0..)
            .map(|k| first + f64::from(k) * period)
            .take_while(|&i| i.round() < kick.len() as f64);
        let bar_start = first + first_bar(kick, beats) as f64 * period;
        // Flux registers an onset at the centre of the window that first contains it.
        let latency = WINDOW as f64 / 2.0 / f64::from(self.rate);
        Some(Grid {
            bpm,
            downbeat_seconds: bar_start / fps + latency,
        })
    }
}

/// Which of the first four `beats` (frames of `kick`) starts the first bar: that of the first kick.
fn first_bar(kick: &[f32], beats: impl Iterator<Item = f64>) -> usize {
    let strengths: Vec<f32> = beats
        .map(|frame| frame.round() as usize)
        .map(|i| {
            kick[i.saturating_sub(1)..(i + 2).min(kick.len())]
                .iter()
                .sum()
        })
        .collect();
    let mut sorted = strengths.clone();
    sorted.sort_by(f32::total_cmp);
    let median = sorted[sorted.len() / 2];
    strengths
        .iter()
        .position(|&s| s > 0.5 * median)
        .unwrap_or(0)
        % 4
}

/// Period among those within 3% of `coarse` BPM that gathers the onsets most sharply.
fn refine_tempo(envelope: &[f32], fps: f64, coarse: f64) -> f64 {
    let search = |from: f64, to: f64, step: f64| {
        let steps = ((to - from) / step).round() as usize;
        (0..=steps)
            .map(|i| from + i as f64 * step)
            .map(|bpm| (bpm, fold(envelope, fps * 60.0 / bpm).0))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(coarse, |(bpm, _)| bpm)
    };
    // Steps small enough that the beats drift at most an eighth of a beat over the
    // whole track: a coarser one can step over the peak, which narrows as tracks lengthen.
    let beats = envelope.len() as f64 / fps * coarse / 60.0;
    let step = coarse / (8.0 * beats);
    let near = search(coarse * 0.97, coarse * 1.03, step);
    search(near - step, near + step, step / 10.0)
}

/// Folds `envelope` onto one `period` (in frames): how much its peak stands
/// out of the folded mean, and the peak's phase in frames.
fn fold(envelope: &[f32], period: f64) -> (f64, f64) {
    let mut bins = [0.0f64; PHASE_BINS];
    for (i, v) in envelope.iter().enumerate() {
        let i = i as f64;
        // `i % period` is libm's fmod, much slower than this same remainder.
        let phase = (-(i / period).floor()).mul_add(period, i);
        bins[(phase / period * PHASE_BINS as f64) as usize % PHASE_BINS] += f64::from(*v);
    }
    let at = |b: usize| bins[b % PHASE_BINS];
    let smooth: Vec<f64> = (0..PHASE_BINS)
        .map(|b| at(b + PHASE_BINS - 1) + 2.0 * at(b) + at(b + 1))
        .collect();
    let (peak, &top) = (smooth.iter().enumerate())
        .max_by(|a, b| a.1.total_cmp(b.1))
        .expect("PHASE_BINS > 0");
    let mean = smooth.iter().sum::<f64>() / PHASE_BINS as f64;
    let before = smooth[(peak + PHASE_BINS - 1) % PHASE_BINS];
    let after = smooth[(peak + 1) % PHASE_BINS];
    let curve = before - 2.0 * top + after;
    let offset = if curve.abs() > 1e-12 {
        (0.5 * (before - after) / curve).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    let sharpness = if mean > 0.0 { top / mean } else { 0.0 };
    (
        sharpness,
        (peak as f64 + offset + 0.5) / PHASE_BINS as f64 * period,
    )
}

/// Autocorrelation lag (in envelope frames) of the beat period, if the track has a steady one.
fn beat_lag(flux: &[f32], fps: f32) -> Option<usize> {
    let min_lag = (fps * 60.0 / BPM_MAX).round().max(1.0) as usize;
    let max_lag = (fps * 60.0 / BPM_MIN).ceil().min(flux.len() as f32 - 1.0) as usize;
    let mean = flux.iter().sum::<f32>() / flux.len() as f32;

    let (best, score) = (min_lag..=max_lag)
        .map(|lag| (lag, autocorrelation(flux, mean, lag)))
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    if score < 0.1 {
        return None;
    }
    // Octave suppression: if an exact divisor of the winning lag correlates
    // almost as well, the signal is pulsing at the faster rate too.
    let mut lag = best;
    let mut k = 2;
    while lag.is_multiple_of(k) && autocorrelation(flux, mean, lag / k) > score * 0.85 {
        lag /= k;
        k *= 2;
    }
    let dotted = (lag as f32 * 2.0 / 3.0).round() as usize;
    if let Some((faster, triplet)) = (dotted.saturating_sub(1)..=dotted + 1)
        .filter(|&d| d >= min_lag)
        .map(|d| (d, autocorrelation(flux, mean, d)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        && triplet > autocorrelation(flux, mean, lag) * TRIPLET_RATIO
    {
        lag = faster;
    }
    Some(lag)
}

/// Pearson correlation of `flux` with itself `lag` frames later.
fn autocorrelation(flux: &[f32], mean: f32, lag: usize) -> f32 {
    let (mut num, mut den_a, mut den_b) = (0.0f32, 0.0f32, 0.0f32);
    for (a, b) in flux.iter().zip(&flux[lag..]) {
        let (a, b) = (a - mean, b - mean);
        num += a * b;
        den_a += a * a;
        den_b += b * b;
    }
    if den_a < 1e-6 || den_b < 1e-6 {
        return 0.0;
    }
    num / (den_a * den_b).sqrt()
}
