//! True peaks over −1 dBTP turned down from 2 ms ahead, the gain back up by 1 dB per 100 ms: a track never over it
//! comes out exactly as it went in.

use std::collections::VecDeque;
use std::f64::consts::PI;

/// Frames on either side of a point between two, to find the peak there.
const TAPS: usize = 8;

pub(super) struct Ceiling {
    level: f32,
    /// Blackman-windowed sincs to the three points 4× oversampling, as BS.1770 does, puts between frames `TAPS - 1`
    /// and `TAPS`.
    sincs: [[f32; 2 * TAPS]; 3],
    lookahead: usize,
    /// From the next frame out to the last in.
    frames: VecDeque<[f32; 2]>,
    count: u64,
    /// (frame, gain keeping it and what follows it under `level`), the lowest from each frame on: gains rising.
    lowest: VecDeque<(u64, f32)>,
    /// The lowest gains within `TAPS` before and `lookahead + TAPS` after each of the last `lookahead` frames, and
    /// their sum: a gain steady over the frames a true peak is made of.
    lows: VecDeque<f32>,
    sum: f64,
    gain: f32,
    release: f32,
}

impl Ceiling {
    pub(super) fn new(rate: f64) -> Self {
        let sincs = std::array::from_fn(|point| {
            std::array::from_fn(|tap| {
                let t = tap as f64 - (TAPS - 1) as f64 - (point + 1) as f64 / 4.0;
                let x = PI * t / (TAPS as f64 + 1.0);
                let window = 0.42 + 0.5 * x.cos() + 0.08 * (2.0 * x).cos();
                ((PI * t).sin() / (PI * t) * window) as f32
            })
        });
        let lookahead = (0.002 * rate) as usize;
        // 0.1 dB under −1: 16 taps miss up to 0.05 dB of a peak made of the highest frequencies.
        let level = 10f32.powf(-1.1 / 20.0);
        Self {
            level,
            sincs,
            lookahead,
            frames: VecDeque::new(),
            count: 0,
            lowest: VecDeque::new(),
            lows: vec![1.0; lookahead].into(),
            sum: lookahead as f64,
            gain: 1.0,
            release: (1.0 - 10f32.powf(-1.0 / 20.0)) / (0.1 * rate as f32),
        }
    }

    /// Appends to `out` the frames of `frames`, `delay` later.
    pub(super) fn push(&mut self, frames: &[[f32; 2]], out: &mut Vec<[f32; 2]>) {
        for &frame in frames {
            self.frames.push_back(frame);
            self.count += 1;
            if let Some(gain) = self.next_gain() {
                let frame = self.frames.pop_front().unwrap();
                out.push(frame.map(|x| x * gain));
            }
        }
    }

    /// Appends the frames still held, once the last went through `push`.
    pub(super) fn finish(&mut self, out: &mut Vec<[f32; 2]>) {
        self.push(&vec![[0.0; 2]; self.delay()], out);
    }

    fn delay(&self) -> usize {
        self.lookahead + 2 * TAPS - 1
    }

    /// The gain of the frame `delay` before the last in, once there is one.
    fn next_gain(&mut self) -> Option<f32> {
        let held = self.frames.len();
        let at = |i: usize| {
            (self.frames.get((held + i).wrapping_sub(2 * TAPS))).map_or([0.0; 2], |f| *f)
        };
        let peak = (self.sincs.iter().flat_map(|sinc| {
            [0, 1].map(|c| (0..2 * TAPS).map(|i| at(i)[c] * sinc[i]).sum::<f32>())
        }))
        .chain(at(TAPS - 1))
        .fold(0f32, |peak, x| peak.max(x.abs()));
        let frame = (self.count - 1).checked_sub(TAPS as u64)?;
        let needed = (self.level / peak).min(1.0);
        while self.lowest.back().is_some_and(|&(_, g)| g >= needed) {
            self.lowest.pop_back();
        }
        self.lowest.push_back((frame, needed));
        let out = frame.checked_sub((self.lookahead + TAPS) as u64 - 1)?;
        while self
            .lowest
            .front()
            .is_some_and(|&(f, _)| f + (TAPS as u64) < out)
        {
            self.lowest.pop_front();
        }
        let low = self.lowest.front().unwrap().1;
        self.sum += f64::from(low) - f64::from(self.lows.pop_front().unwrap());
        self.lows.push_back(low);
        let average = (self.sum / self.lookahead as f64).min(1.0) as f32;
        self.gain = average.min(self.gain + self.release);
        Some(self.gain)
    }
}
