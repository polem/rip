//! The processing chain from a take to a track: DC and rumble removal, mono bass, declick, decrackle, de-essing,
//! colour, then the normalising gain or, without it, a ceiling at −1 dBTP, the same for preview and export.

use std::collections::VecDeque;
use std::f64::consts::{FRAC_1_SQRT_2, TAU};

use serde::{Deserialize, Serialize};

use ceiling::Ceiling;
use declick::{Declicker, clicks, crackle};
use deess::Deesser;
use punch::Punch;

mod ceiling;
mod declick;
mod deess;
mod punch;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Colour {
    #[default]
    Neutral,
    Warm,
    Bright,
    Club,
    /// Peaks of three bands gently compressed.
    Punch,
    /// The side widened between 300 Hz and 8 kHz.
    Wide,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sound {
    /// Stored under a key of its own detector: albums saved while the one before smeared hi-hats, and so was turned
    /// off, take this one's default.
    #[serde(rename = "learned_declick")]
    pub declick: bool,
    /// 0 to 1: more of the faintest clicks found, and more of the music's transients taken for them.
    pub declick_sensitivity: f32,
    /// Crackle too low for the declicker, after it.
    pub decrackle: bool,
    /// 0 to 1: more of the quietest crackle found, and more of the music's transients taken for it.
    pub decrackle_sensitivity: f32,
    /// Also removes the DC offset.
    pub rumble: bool,
    /// 20 to 30: the rumble filter's cutoff.
    pub rumble_hz: f32,
    /// Left and right summed below `mono_bass_hz`, 80 to 150: records are cut with mono bass, so what differs there
    /// is the turntable's vertical rumble.
    pub mono_bass: bool,
    pub mono_bass_hz: f32,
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
            declick_sensitivity: 0.5,
            decrackle: true,
            decrackle_sensitivity: 0.5,
            rumble: true,
            rumble_hz: 20.0,
            mono_bass: true,
            mono_bass_hz: 100.0,
            normalise: true,
            colour: Colour::Neutral,
            intensity: 0.5,
            deess: false,
            deess_intensity: 0.5,
        }
    }
}

impl Sound {
    /// The chain without its repairs, which cost most of it.
    pub fn unrepaired(self) -> Self {
        Self {
            declick: false,
            decrackle: false,
            deess: false,
            ..self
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
    rumble: Option<[Biquad; 2]>,
    mono_bass: Option<[Crossover; 2]>,
    declicker: Option<Declicker>,
    decrackler: Option<Declicker>,
    deesser: Option<Deesser>,
    shelves: Vec<[Biquad; 2]>,
    saturation: f64,
    punch: Option<Punch>,
    wide: Option<Wide>,
    gain: f32,
    ceiling: Option<Ceiling>,
    /// The declicker's input not yet answered, when only what it removes is heard.
    removed: Option<VecDeque<[f32; 2]>>,
}

impl Processor {
    pub fn new(rate: u32, sound: &Sound) -> Self {
        let rate = f64::from(rate);
        let stereo = |b: Biquad| [b.clone(), b];
        let rumble_hz = f64::from(sound.rumble_hz.clamp(20.0, 30.0));
        let mono_bass_hz = f64::from(sound.mono_bass_hz.clamp(80.0, 150.0));
        let intensity = f64::from(sound.intensity.clamp(0.0, 1.0));
        let db = 2.5 * intensity;
        let mut shelves = Vec::new();
        let mut saturation = 0.0;
        let (mut punch, mut wide) = (None, None);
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
                Colour::Punch => punch = Some(Punch::new(rate, intensity)),
                Colour::Wide => wide = Some(Wide::new(rate, intensity)),
            }
        }
        Self {
            dc: sound
                .rumble
                .then(|| [OnePole::new(rate), OnePole::new(rate)]),
            rumble: (sound.rumble)
                .then(|| stereo(Biquad::high_pass(rate, rumble_hz, FRAC_1_SQRT_2))),
            mono_bass: (sound.mono_bass)
                .then(|| [(); 2].map(|_| Crossover::new(rate, mono_bass_hz))),
            declicker: (sound.declick)
                .then(|| Declicker::new(rate, &clicks(sound.declick_sensitivity))),
            decrackler: (sound.decrackle)
                .then(|| Declicker::new(rate, &crackle(sound.decrackle_sensitivity))),
            deesser: sound
                .deess
                .then(|| Deesser::new(rate, sound.deess_intensity)),
            shelves,
            saturation,
            punch,
            wide,
            gain: 1.0,
            ceiling: (!sound.normalise).then(|| Ceiling::new(rate)),
            removed: None,
        }
    }

    /// Only what declick takes out of `sound`'s chain, declick on or off: the clicks, to listen to, never exported.
    pub fn removed_clicks(rate: u32, sound: &Sound) -> Self {
        let sound = Sound {
            declick: true,
            decrackle: false,
            deess: false,
            normalise: true,
            colour: Colour::Neutral,
            ..*sound
        };
        Self {
            removed: Some(VecDeque::new()),
            ..Self::new(rate, &sound)
        }
    }

    /// Applies `gain` after everything else: the normalising one, from a first pass's peak.
    pub fn with_gain(self, gain: f32) -> Self {
        Self { gain, ..self }
    }

    pub fn set_gain(&mut self, gain: f32) {
        self.gain = gain;
    }

    /// Clicks repaired so far, counted per channel.
    pub fn clicks(&self) -> usize {
        self.declicker.as_ref().map_or(0, |d| d.clicks)
    }

    /// Appends to `out` the processed frames of `frames`, the declickers', de-esser's and ceiling's lookahead later.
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
            if let Some(removed) = &mut self.removed {
                removed.extend(&input);
            }
            declicker.push(&input, out);
            if finish {
                declicker.finish(out);
            }
        }
        if let Some(removed) = &mut self.removed {
            for frame in &mut out[from..] {
                let input = removed.pop_front().unwrap();
                *frame = [0, 1].map(|c| input[c] - frame[c]);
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
        if let Some(ceiling) = &mut self.ceiling {
            let input = out.split_off(from);
            ceiling.push(&input, out);
            if finish {
                ceiling.finish(out);
            }
        }
    }

    fn filter(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let mut frame = frame.map(f64::from);
        if let Some(dc) = &mut self.dc {
            for (x, dc) in frame.iter_mut().zip(dc) {
                *x = dc.run(*x);
            }
        }
        if let Some(rumble) = &mut self.rumble {
            for (x, biquad) in frame.iter_mut().zip(rumble) {
                *x = biquad.run(*x);
            }
        }
        if let Some(split) = &mut self.mono_bass {
            let [(left_low, left), (right_low, right)] = [0, 1].map(|c| split[c].split(frame[c]));
            let low = (left_low + right_low) / 2.0;
            frame = [low + left, low + right];
        }
        frame.map(|x| x as f32)
    }

    fn colour_and_gain(&mut self, from: usize, out: &mut [[f32; 2]]) {
        if self.shelves.is_empty()
            && self.punch.is_none()
            && self.wide.is_none()
            && self.gain == 1.0
        {
            return;
        }
        // Soft saturation with a unit slope at zero: it thickens peaks without changing the level of the rest.
        const DRIVE: f32 = 2.0;
        let saturation = self.saturation as f32;
        for frame in &mut out[from..] {
            *frame = run(&mut self.shelves, *frame);
            if let Some(punch) = &mut self.punch {
                *frame = punch.run(*frame);
            }
            if let Some(wide) = &mut self.wide {
                *frame = wide.run(*frame);
            }
        }
        for x in out[from..].as_flattened_mut() {
            if saturation > 0.0 {
                *x += saturation * ((DRIVE * *x).tanh() / DRIVE - *x);
            }
            *x *= self.gain;
        }
    }
}

/// A 4th-order Linkwitz-Riley crossover: its two sides sum back to an all-pass, flat.
struct Crossover {
    low: [Biquad; 2],
    high: [Biquad; 2],
}

impl Crossover {
    fn new(rate: f64, hz: f64) -> Self {
        let twice = |b: Biquad| [b.clone(), b];
        Self {
            low: twice(Biquad::low_pass(rate, hz, FRAC_1_SQRT_2)),
            high: twice(Biquad::high_pass(rate, hz, FRAC_1_SQRT_2)),
        }
    }

    fn split(&mut self, x: f64) -> (f64, f64) {
        let run = |biquads: &mut [Biquad; 2]| biquads.iter_mut().fold(x, |x, b| b.run(x));
        (run(&mut self.low), run(&mut self.high))
    }
}

/// The side raised by up to 2 dB between shelves at 300 Hz and 8 kHz: the bass stays mono, the crackle above stays
/// narrow, and the mid is untouched.
struct Wide {
    shelves: [Biquad; 2],
    gain: f64,
}

impl Wide {
    fn new(rate: f64, intensity: f64) -> Self {
        let db = 2.0 * intensity;
        Self {
            shelves: [
                Biquad::low_shelf(rate, 300.0, -db),
                Biquad::high_shelf(rate, 8000.0, -db),
            ],
            gain: 10f64.powf(db / 20.0),
        }
    }

    fn run(&mut self, [left, right]: [f32; 2]) -> [f32; 2] {
        let (left, right) = (f64::from(left), f64::from(right));
        let mid = (left + right) / 2.0;
        let side =
            self.gain * (self.shelves.iter_mut()).fold((left - right) / 2.0, |x, b| b.run(x));
        [(mid + side) as f32, (mid - side) as f32]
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

    fn low_pass(rate: f64, hz: f64, q: f64) -> Self {
        let (cos, sin) = ((TAU * hz / rate).cos(), (TAU * hz / rate).sin());
        let alpha = sin / (2.0 * q);
        let b = (1.0 - cos) / 2.0;
        Self::new([b, 2.0 * b, b], [1.0 + alpha, -2.0 * cos, 1.0 - alpha])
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
