//! Integrated loudness, ITU-R BS.1770-4 (K-weighted, gated, in 100 ms blocks), and a track's through its chain.

use std::f64::consts::PI;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, ensure};

use crate::ports::Store;
use crate::sound::{Processor, Sound};

/// ReplayGain 2's reference, EBU R128's −23 LUFS raised by 5 dB.
pub const REFERENCE_LUFS: f64 = -18.0;

/// Transposed direct form II, one state per stereo side.
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [[f64; 2]; 2],
}

impl Biquad {
    fn tick(&mut self, side: usize, x: f64) -> f64 {
        let z = &mut self.z[side];
        let y = self.b[0] * x + z[0];
        z[0] = self.b[1] * x - self.a[0] * y + z[1];
        z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// The K-weighting's two stages, as BS.1770 gives them at 48 kHz, for any rate.
fn k_weighting(rate: u32) -> [Biquad; 2] {
    let rate = f64::from(rate);
    let k = |f0: f64| (PI * f0 / rate).tan();
    let (k1, q1) = (k(1681.974450955533), 0.7071752369554196);
    let vh = 10f64.powf(3.999843853973347 / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a1 = 1.0 + k1 / q1 + k1 * k1;
    let shelf = Biquad {
        b: [
            (vh + vb * k1 / q1 + k1 * k1) / a1,
            2.0 * (k1 * k1 - vh) / a1,
            (vh - vb * k1 / q1 + k1 * k1) / a1,
        ],
        a: [2.0 * (k1 * k1 - 1.0) / a1, (1.0 - k1 / q1 + k1 * k1) / a1],
        z: [[0.0; 2]; 2],
    };
    let (k2, q2) = (k(38.13547087602444), 0.5003270373238773);
    let a2 = 1.0 + k2 / q2 + k2 * k2;
    let high_pass = Biquad {
        b: [1.0, -2.0, 1.0],
        a: [2.0 * (k2 * k2 - 1.0) / a2, (1.0 - k2 / q2 + k2 * k2) / a2],
        z: [[0.0; 2]; 2],
    };
    [shelf, high_pass]
}

pub struct Loudness {
    filters: [Biquad; 2],
    block: usize,
    in_block: usize,
    energy: f64,
    /// Mean square of each 100 ms, both sides summed.
    blocks: Vec<f64>,
    /// The highest sample, linear.
    pub peak: f32,
}

impl Loudness {
    pub fn new(rate: u32) -> Self {
        Self {
            filters: k_weighting(rate),
            block: rate as usize / 10,
            in_block: 0,
            energy: 0.0,
            blocks: Vec::new(),
            peak: 0.0,
        }
    }

    pub fn push(&mut self, frames: &[[f32; 2]]) {
        let [shelf, high_pass] = &mut self.filters;
        for frame in frames {
            for (side, &x) in frame.iter().enumerate() {
                self.peak = self.peak.max(x.abs());
                let y = high_pass.tick(side, shelf.tick(side, f64::from(x)));
                self.energy += y * y;
            }
            self.in_block += 1;
            if self.in_block == self.block {
                self.blocks.push(self.energy / self.block as f64);
                (self.in_block, self.energy) = (0, 0.0);
            }
        }
    }

    /// The mean squares of its 400 ms windows, overlapping by 75 %: an album's are its tracks'.
    pub fn windows(&self) -> impl Iterator<Item = f64> {
        self.blocks.windows(4).map(|w| w.iter().sum::<f64>() / 4.0)
    }

    /// None for silence.
    pub fn lufs(&self) -> Option<f64> {
        integrated(self.windows())
    }
}

/// The gated loudness of `windows`, in LUFS: none for silence.
pub fn integrated(windows: impl Iterator<Item = f64>) -> Option<f64> {
    let lufs = |energy: f64| -0.691 + 10.0 * energy.log10();
    let windows: Vec<f64> = windows.collect();
    let mean_above = |gate: f64| {
        let above: Vec<f64> = (windows.iter().copied())
            .filter(|&e| lufs(e) > gate)
            .collect();
        (!above.is_empty()).then(|| above.iter().sum::<f64>() / above.len() as f64)
    };
    let relative_gate = lufs(mean_above(-70.0)?) - 10.0;
    Some(lufs(mean_above(relative_gate.max(-70.0))?))
}

/// The sound of `range` of the take `file` through `sound`'s chain before any normalising gain, but for its repairs:
/// they cost most of the chain and seldom move its loudness or its peak, which only a click louder than the music
/// leaves higher. Nothing more is read once `stop` is set.
pub(crate) fn measured(
    store: &dyn Store,
    album: &str,
    file: &str,
    rate: u32,
    range: Range<u64>,
    sound: &Sound,
    stop: &AtomicBool,
) -> Result<Loudness> {
    let mut processor = Processor::new(rate, &sound.unrepaired());
    let mut loudness = Loudness::new(rate);
    let mut out = Vec::new();
    let second = u64::from(rate);
    for start in range.clone().step_by(usize::try_from(second)?) {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        store.read(
            album,
            file,
            start,
            second.min(range.end - start),
            &mut |frames| {
                processor.process(frames, &mut out);
                loudness.push(&out);
                out.clear();
            },
        )?;
    }
    processor.finish(&mut out);
    loudness.push(&out);
    // An unbounded peak would normalise the album to silence without a word.
    ensure!(loudness.peak.is_finite(), "the sound processing diverged");
    Ok(loudness)
}
