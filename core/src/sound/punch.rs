//! Each of three bands' peaks over its own recent level turned down, up to 1.5:1, slowly enough to keep their attack.
//! Quiet passages and fades come out at most 1 dB louder: the gain never rises above the makeup, at most 1 dB, nor
//! falls more than 1 dB below it, which is as much as normalising can then raise everything by.

use std::f64::consts::FRAC_1_SQRT_2;

use super::Biquad;

/// −120 dB: digital silence is a division by zero.
const FLOOR: f64 = 1e-12;

/// Below 200 Hz, to 3 kHz, and above. Each high side is the input less its low side, so uncompressed bands sum back
/// to the input exactly: an all-pass's moved peaks would change the normalising gain by up to 3 dB.
struct Bands {
    low: [Biquad; 2],
    middle: [Biquad; 2],
}

impl Bands {
    fn new(rate: f64) -> Self {
        let linkwitz_riley = |hz: f64| [(); 2].map(|_| Biquad::low_pass(rate, hz, FRAC_1_SQRT_2));
        Self {
            low: linkwitz_riley(200.0),
            middle: linkwitz_riley(3000.0),
        }
    }

    fn split(&mut self, x: f64) -> [f64; 3] {
        let low = self.low.iter_mut().fold(x, |x, b| b.run(x));
        let middle = self.middle.iter_mut().fold(x - low, |x, b| b.run(x));
        [low, middle, x - low - middle]
    }
}

pub(super) struct Punch {
    bands: [Bands; 2],
    /// Each band's power over the attack time, its average over seconds, and its gain.
    power: [f64; 3],
    average: [f64; 3],
    gain: [f64; 3],
    /// Half of 1 − 1/ratio: the power of a power ratio that is the gain.
    exponent: f64,
    makeup: f64,
    deepest: f64,
    attack: f64,
    release: f64,
    slow: f64,
}

impl Punch {
    pub(super) fn new(rate: f64, intensity: f64) -> Self {
        let coefficient = |seconds: f64| 1.0 - (-1.0 / (seconds * rate)).exp();
        let ratio = 1.0 + 0.5 * intensity;
        Self {
            bands: [Bands::new(rate), Bands::new(rate)],
            power: [0.0; 3],
            average: [0.0; 3],
            gain: [1.0; 3],
            exponent: (1.0 - 1.0 / ratio) / 2.0,
            makeup: 10f64.powf(intensity / 20.0),
            deepest: 10f64.powf(-1.0 / 20.0),
            attack: coefficient(0.025),
            release: coefficient(0.25),
            slow: coefficient(3.0),
        }
    }

    pub(super) fn run(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let [left, right] = [0, 1].map(|c| self.bands[c].split(f64::from(frame[c])));
        let mut out = [0.0; 2];
        for band in 0..3 {
            let power = (left[band] * left[band] + right[band] * right[band]) / 2.0;
            self.power[band] += self.attack * (power - self.power[band]);
            self.average[band] += self.slow * (power - self.average[band]);
            let target = ((self.average[band] + FLOOR) / (self.power[band] + FLOOR))
                .min(1.0)
                .powf(self.exponent)
                .max(self.deepest);
            let gain = &mut self.gain[band];
            *gain = if target < *gain {
                target
            } else {
                *gain + self.release * (target - *gain)
            };
            out[0] += *gain * left[band];
            out[1] += *gain * right[band];
        }
        out.map(|x| (self.makeup * x) as f32)
    }
}
