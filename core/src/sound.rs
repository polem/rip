//! The processing chain from a take to a track: DC and rumble removal, declick, decrackle, de-essing, colour, then the
//! normalising gain, the same for preview and export.

use std::f64::consts::TAU;

use serde::{Deserialize, Serialize};

use declick::{CLICKS, Declicker, crackle};
use deess::Deesser;

mod declick;
mod deess;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Colour {
    #[default]
    Neutral,
    Warm,
    Bright,
    Club,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sound {
    /// Stored under a key of its own detector: albums saved while the one before smeared hi-hats, and so was turned
    /// off, take this one's default.
    #[serde(rename = "learned_declick")]
    pub declick: bool,
    /// Crackle too low for the declicker, after it.
    pub decrackle: bool,
    /// 0 to 1: more of the quietest crackle found, and more of the music's transients taken for it.
    pub decrackle_sensitivity: f32,
    /// Also removes the DC offset.
    pub rumble: bool,
    /// Peak to −1 dBFS over the whole track.
    pub normalise: bool,
    pub colour: Colour,
    /// 0 to 1: the colour's strength.
    pub intensity: f32,
    pub deess: bool,
    /// 0 to 1: the deepest cut of sibilance, up to 8 dB.
    pub deess_intensity: f32,
}

impl Default for Sound {
    fn default() -> Self {
        Self {
            declick: true,
            decrackle: true,
            decrackle_sensitivity: 0.5,
            rumble: true,
            normalise: true,
            colour: Colour::Neutral,
            intensity: 0.5,
            deess: false,
            deess_intensity: 0.5,
        }
    }
}

/// The gain bringing a track whose processed peak is `peak` to −1 dBFS: none for a silent track.
pub fn normalising_gain(peak: f32) -> f32 {
    if peak == 0.0 {
        1.0
    } else {
        10f32.powf(-1.0 / 20.0) / peak
    }
}

/// Processes a track's frames as they come, in blocks of any size: as many come out as go in.
pub struct Processor {
    dc: Option<[OnePole; 2]>,
    rumble: Vec<[Biquad; 2]>,
    declicker: Option<Declicker>,
    decrackler: Option<Declicker>,
    deesser: Option<Deesser>,
    shelves: Vec<[Biquad; 2]>,
    saturation: f64,
    gain: f32,
}

impl Processor {
    pub fn new(rate: u32, sound: &Sound) -> Self {
        let rate = f64::from(rate);
        let stereo = |b: Biquad| [b.clone(), b];
        let mut rumble = Vec::new();
        if sound.rumble {
            // A 4th-order Butterworth high-pass: two biquads at these Qs; 20 Hz is below any record's music.
            rumble.extend([0.5412, 1.3066].map(|q| stereo(Biquad::high_pass(rate, 20.0, q))));
        }
        let db = 2.5 * f64::from(sound.intensity.clamp(0.0, 1.0));
        let mut shelves = Vec::new();
        let mut saturation = 0.0;
        if db > 0.0 {
            let mut shelf = |shelf: fn(f64, f64, f64) -> Biquad, hz: f64, db: f64| {
                // Shelves past Nyquist do not exist: low rates move them down.
                shelves.push(stereo(shelf(rate, hz.min(0.4 * rate), db)))
            };
            match sound.colour {
                Colour::Neutral => {}
                Colour::Warm => {
                    shelf(Biquad::low_shelf, 300.0, db);
                    shelf(Biquad::high_shelf, 6000.0, -db);
                }
                Colour::Bright => shelf(Biquad::high_shelf, 8000.0, db),
                Colour::Club => {
                    shelf(Biquad::low_shelf, 100.0, db);
                    saturation = 0.2 * db / 2.5;
                }
            }
        }
        Self {
            dc: sound
                .rumble
                .then(|| [OnePole::new(rate), OnePole::new(rate)]),
            rumble,
            declicker: sound.declick.then(|| Declicker::new(rate, &CLICKS)),
            decrackler: (sound.decrackle)
                .then(|| Declicker::new(rate, &crackle(sound.decrackle_sensitivity))),
            deesser: sound
                .deess
                .then(|| Deesser::new(rate, sound.deess_intensity)),
            shelves,
            saturation,
            gain: 1.0,
        }
    }

    /// Applies `gain` after everything else: the normalising one, from a first pass's peak.
    pub fn with_gain(self, gain: f32) -> Self {
        Self { gain, ..self }
    }

    /// Clicks repaired so far, counted per channel.
    pub fn clicks(&self) -> usize {
        self.declicker.as_ref().map_or(0, |d| d.clicks)
    }

    /// Appends to `out` the processed frames of `frames`, the declickers' and de-esser's lookahead later.
    pub fn process(&mut self, frames: &[[f32; 2]], out: &mut Vec<[f32; 2]>) {
        let from = out.len();
        out.extend(frames.iter().map(|&frame| self.filter(frame)));
        self.stages(from, out, false);
    }

    /// Appends the frames still held for lookahead, once the track's last ones went through `process`.
    pub fn finish(&mut self, out: &mut Vec<[f32; 2]>) {
        let from = out.len();
        self.stages(from, out, true);
    }

    /// Runs `out[from..]` through the stages after the filters, each one's lookahead let out on `finish`.
    fn stages(&mut self, from: usize, out: &mut Vec<[f32; 2]>, finish: bool) {
        for declicker in [&mut self.declicker, &mut self.decrackler]
            .into_iter()
            .flatten()
        {
            let input = out.split_off(from);
            declicker.push(&input, out);
            if finish {
                declicker.finish(out);
            }
        }
        if let Some(deesser) = &mut self.deesser {
            let input = out.split_off(from);
            deesser.push(&input, out);
            if finish {
                deesser.finish(out);
            }
        }
        self.colour_and_gain(from, out);
    }

    fn filter(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let mut frame = frame.map(f64::from);
        if let Some(dc) = &mut self.dc {
            for (x, dc) in frame.iter_mut().zip(dc) {
                *x = dc.run(*x);
            }
        }
        run(&mut self.rumble, frame.map(|x| x as f32))
    }

    fn colour_and_gain(&mut self, from: usize, out: &mut [[f32; 2]]) {
        if self.shelves.is_empty() && self.gain == 1.0 {
            return;
        }
        // Soft saturation with a unit slope at zero: it thickens peaks without changing the level of the rest.
        const DRIVE: f32 = 2.0;
        let saturation = self.saturation as f32;
        for frame in &mut out[from..] {
            *frame = run(&mut self.shelves, *frame);
        }
        for x in out[from..].as_flattened_mut() {
            if saturation > 0.0 {
                *x += saturation * ((DRIVE * *x).tanh() / DRIVE - *x);
            }
            *x *= self.gain;
        }
    }
}

fn run(filters: &mut [[Biquad; 2]], frame: [f32; 2]) -> [f32; 2] {
    let mut frame = frame.map(f64::from);
    for stereo in filters {
        for (x, biquad) in frame.iter_mut().zip(stereo) {
            *x = biquad.run(*x);
        }
    }
    frame.map(|x| x as f32)
}

struct OnePole {
    pole: f64,
    x: f64,
    y: f64,
}

impl OnePole {
    /// A high-pass at 5 Hz: it takes the offset out without touching the lowest notes.
    fn new(rate: f64) -> Self {
        Self {
            pole: (-TAU * 5.0 / rate).exp(),
            x: 0.0,
            y: 0.0,
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        self.y = x - self.x + self.pole * self.y;
        self.x = x;
        self.y
    }
}

/// Robert Bristow-Johnson's cookbook filters, in transposed direct form II.
#[derive(Clone)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    s: [f64; 2],
}

impl Biquad {
    fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Self {
            b: b.map(|b| b / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
            s: [0.0; 2],
        }
    }

    fn high_pass(rate: f64, hz: f64, q: f64) -> Self {
        let (cos, sin) = ((TAU * hz / rate).cos(), (TAU * hz / rate).sin());
        let alpha = sin / (2.0 * q);
        let b = (1.0 + cos) / 2.0;
        Self::new([b, -2.0 * b, b], [1.0 + alpha, -2.0 * cos, 1.0 - alpha])
    }

    /// Unity gain at `hz`.
    fn band_pass(rate: f64, hz: f64, q: f64) -> Self {
        let (cos, sin) = ((TAU * hz / rate).cos(), (TAU * hz / rate).sin());
        let alpha = sin / (2.0 * q);
        Self::new([alpha, 0.0, -alpha], [1.0 + alpha, -2.0 * cos, 1.0 - alpha])
    }

    fn low_shelf(rate: f64, hz: f64, db: f64) -> Self {
        let (a, cos, beta) = Self::shelf(rate, hz, db);
        Self::new(
            [
                a * ((a + 1.0) - (a - 1.0) * cos + beta),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                a * ((a + 1.0) - (a - 1.0) * cos - beta),
            ],
            [
                (a + 1.0) + (a - 1.0) * cos + beta,
                -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                (a + 1.0) + (a - 1.0) * cos - beta,
            ],
        )
    }

    fn high_shelf(rate: f64, hz: f64, db: f64) -> Self {
        let (a, cos, beta) = Self::shelf(rate, hz, db);
        Self::new(
            [
                a * ((a + 1.0) + (a - 1.0) * cos + beta),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                a * ((a + 1.0) + (a - 1.0) * cos - beta),
            ],
            [
                (a + 1.0) - (a - 1.0) * cos + beta,
                2.0 * ((a - 1.0) - (a + 1.0) * cos),
                (a + 1.0) - (a - 1.0) * cos - beta,
            ],
        )
    }

    /// A shelf's `A`, `cos w0` and `2 sqrt(A) alpha`, at the steepest slope without overshoot.
    fn shelf(rate: f64, hz: f64, db: f64) -> (f64, f64, f64) {
        let a = 10f64.powf(db / 40.0);
        let w = TAU * hz / rate;
        (a, w.cos(), (2.0 * a).sqrt() * w.sin())
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.s[0];
        self.s[0] = self.b[1] * x - self.a[0] * y + self.s[1];
        self.s[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}
