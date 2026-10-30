//! Sibilance turned down: 5 to 10 kHz, while that band carries most of the sound and stands out from its own recent
//! level. Hi-hats and cymbals spread over the whole spectrum and sit on kick and bass, so they never dominate.

use std::collections::VecDeque;

use super::Biquad;

/// The band's share of the sound, in dB, from which a burst starts counting as sibilance, then how far above that
/// it is fully so.
const DOMINANCE: f64 = -9.0;
/// The band's level over its own recent average, in dB, likewise.
const RISE: f64 = 0.0;
const KNEE: f64 = 6.0;
/// −120 dB: digital silence is neither sibilant nor a division by zero.
const FLOOR: f64 = 1e-12;

pub(super) struct Deesser {
    band: [Biquad; 2],
    /// Frames and their band, held until the frames after them decide their gain.
    held: VecDeque<([f32; 2], [f32; 2])>,
    lookahead: usize,
    max_cut: f64,
    fast: f64,
    slow: f64,
    attack: f64,
    release: f64,
    band_power: f64,
    full_power: f64,
    average: f64,
    cut: f64,
}

impl Deesser {
    /// Cuts the band by up to `8 * intensity` dB.
    pub(super) fn new(rate: f64, intensity: f32) -> Self {
        let coefficient = |seconds: f64| 1.0 - (-1.0 / (seconds * rate)).exp();
        let band = Biquad::band_pass(rate, 7071.0, 1.0);
        Self {
            band: [band.clone(), band],
            held: VecDeque::new(),
            lookahead: (0.003 * rate) as usize,
            max_cut: 8.0 * f64::from(intensity.clamp(0.0, 1.0)),
            fast: coefficient(0.004),
            slow: coefficient(1.0),
            attack: coefficient(0.001),
            release: coefficient(0.06),
            band_power: 0.0,
            full_power: 0.0,
            average: 0.0,
            cut: 0.0,
        }
    }

    pub(super) fn push(&mut self, frames: &[[f32; 2]], out: &mut Vec<[f32; 2]>) {
        for &frame in frames {
            let mut band = [0.0; 2];
            for (c, b) in band.iter_mut().enumerate() {
                *b = self.band[c].run(f64::from(frame[c])) as f32;
            }
            self.held.push_back((frame, band));
            let power = |x: [f32; 2]| f64::from(x[0] * x[0] + x[1] * x[1]);
            self.band_power += self.fast * (power(band) - self.band_power);
            self.full_power += self.fast * (power(frame) - self.full_power);
            self.average += self.slow * (power(band) - self.average);
            let db = |a: f64, b: f64| 10.0 * ((a + FLOOR) / (b + FLOOR)).log10();
            let degree = |excess: f64| (excess / KNEE).clamp(0.0, 1.0);
            let target = self.max_cut
                * degree(db(self.band_power, self.full_power) - DOMINANCE)
                    .min(degree(db(self.band_power, self.average) - RISE));
            let speed = if target > self.cut {
                self.attack
            } else {
                self.release
            };
            self.cut += speed * (target - self.cut);
            if self.held.len() > self.lookahead {
                let (frame, band) = self.held.pop_front().unwrap();
                let lost = 1.0 - 10f64.powf(-self.cut / 20.0) as f32;
                out.push([0, 1].map(|c| frame[c] - lost * band[c]));
            }
        }
    }

    /// Lets out the frames held for lookahead, followed by copies of the last: silence would be a step into the band.
    pub(super) fn finish(&mut self, out: &mut Vec<[f32; 2]>) {
        if let Some(&(last, _)) = self.held.back() {
            self.push(&vec![last; self.lookahead], out);
        }
    }
}
