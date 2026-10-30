//! The processing chain from a take to a track: DC and rumble removal, declick, colour, then the normalising
//! gain, the same for preview and export.

use std::f64::consts::TAU;

use serde::{Deserialize, Serialize};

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
    /// Off by default: on real records it still mistakes hi-hats and other transients for clicks and audibly smears
    /// them. Stored under a new key so the `true` every album saved from the old default is dropped.
    #[serde(rename = "repair_clicks")]
    pub declick: bool,
    /// Also removes the DC offset.
    pub rumble: bool,
    /// Peak to −1 dBFS over the whole track.
    pub normalise: bool,
    pub colour: Colour,
    /// 0 to 1: the colour's strength.
    pub intensity: f32,
}

impl Default for Sound {
    fn default() -> Self {
        Self {
            declick: false,
            rumble: true,
            normalise: true,
            colour: Colour::Neutral,
            intensity: 0.5,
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
            declicker: sound.declick.then(|| Declicker::new(rate)),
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

    /// Appends to `out` the processed frames of `frames`, the declicker's lookahead later.
    pub fn process(&mut self, frames: &[[f32; 2]], out: &mut Vec<[f32; 2]>) {
        let from = out.len();
        out.extend(frames.iter().map(|&frame| self.filter(frame)));
        if let Some(declicker) = &mut self.declicker {
            let filtered = out.split_off(from);
            declicker.push(&filtered, out);
        }
        self.colour_and_gain(from, out);
    }

    /// Appends the frames still held for lookahead, once the track's last ones went through `process`.
    pub fn finish(&mut self, out: &mut Vec<[f32; 2]>) {
        let from = out.len();
        if let Some(declicker) = &mut self.declicker {
            declicker.finish(out);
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

/// Linear prediction's order: enough to whiten music, cheap per sample.
const ORDER: usize = 16;
/// A click stands this far above the residual's running mean: conservative, so transients stay.
const ONSET: f32 = 10.0;
/// A click ends where its residual falls below this many running means.
const END: f32 = 3.0;
/// After a click, the residual must be back within this many running means: drums stay loud for longer.
const SETTLED: f32 = 3.0;
/// No click is quieter than −80 dBFS: also keeps silence from flagging everything.
const FLOOR: f32 = 1e-5;

/// Finds clicks as short outliers in a linear-prediction residual, and fills them by prediction from both sides.
struct Declicker {
    /// Longest click: 2 ms.
    gap: usize,
    /// Frames fitting the predictor: 10 ms.
    context: usize,
    /// Decay of the residual's running mean: 5 ms.
    decay: f32,
    /// Filtered frames: `context` decided ones, then those waiting for their lookahead.
    frames: Vec<[f32; 2]>,
    next: usize,
    decided: usize,
    coefficients: [[f32; ORDER]; 2],
    mean: [f32; 2],
    /// Per channel, the first frame decided whose prediction reads no repaired frame: judged against a repair, its
    /// edge looks like a click, and repairs of repairs grow without bound.
    clear: [usize; 2],
    clicks: usize,
}

impl Declicker {
    fn new(rate: f64) -> Self {
        let context = (rate / 100.0) as usize;
        Self {
            gap: (rate / 500.0) as usize,
            context: context.max(ORDER),
            decay: (1000.0 / (5.0 * rate)) as f32,
            frames: Vec::new(),
            next: context.max(ORDER),
            decided: 0,
            coefficients: [[0.0; ORDER]; 2],
            mean: [0.0; 2],
            clear: [context.max(ORDER); 2],
            clicks: 0,
        }
    }

    /// Frames a decision needs after it: a whole click, the residual after it, and the predictor's reach.
    fn lookahead(&self) -> usize {
        2 * self.gap + 2 * ORDER
    }

    fn push(&mut self, frames: &[[f32; 2]], out: &mut Vec<[f32; 2]>) {
        let Some(&first) = frames.first() else {
            return;
        };
        if self.frames.is_empty() {
            // As if the track had always been at its first frame: its start is no click.
            self.frames = vec![first; self.context];
        }
        self.frames.extend(frames);
        while self.next + self.lookahead() < self.frames.len() {
            if self.decided.is_multiple_of(self.context) {
                self.coefficients = [0, 1].map(|c| self.fit(c));
            }
            for c in 0..2 {
                self.decide(c);
            }
            out.push(self.frames[self.next]);
            self.next += 1;
            self.decided += 1;
        }
        if self.next > 4 * self.context {
            self.frames.drain(..self.next - self.context);
            self.next = self.context;
        }
    }

    fn finish(&mut self, out: &mut Vec<[f32; 2]>) {
        if let Some(&last) = self.frames.last() {
            self.push(&vec![last; self.lookahead()], out);
        }
    }

    fn decide(&mut self, c: usize) {
        let n = self.next;
        let base = self.mean[c].max(FLOOR);
        let mut residual = self.residual(c, n).abs();
        if self.decided >= self.clear[c] && residual > ONSET * base {
            // The click ends at the last loud residual followed by a whole predictor's reach of quiet ones: music's
            // residual crosses END somewhere in any 2 ms, so the last crossing in the window is no end.
            let mut end = n;
            let mut i = n + 1;
            while i <= end + ORDER && i < n + self.gap + ORDER {
                if self.residual(c, i).abs() > END * base {
                    end = i;
                }
                i += 1;
            }
            let after = end + 1 + ORDER..end + 1 + ORDER + self.gap;
            let settled = after.map(|i| self.residual(c, i).abs()).sum::<f32>() / self.gap as f32;
            if end < n + self.gap && settled < SETTLED * base && self.repair(c, n, end) {
                self.clear[c] = self.decided + end + 1 + ORDER - n;
                self.clicks += 1;
                residual = self.residual(c, n).abs();
            }
        }
        self.mean[c] += self.decay * (residual.min(ONSET * base) - self.mean[c]);
    }

    fn residual(&self, c: usize, i: usize) -> f32 {
        let past = (1..=ORDER).map(|k| self.coefficients[c][k - 1] * self.frames[i - k][c]);
        self.frames[i][c] - past.sum::<f32>()
    }

    /// Fills frames `from..=to` by predicting forward from before them and backward from after, cross-faded, unless
    /// the fill would be louder than the click: a worse guess than the click itself.
    fn repair(&mut self, c: usize, from: usize, to: usize) -> bool {
        let a = self.coefficients[c];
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

    /// The predictor of the last `context` decided frames, by Levinson-Durbin on their autocorrelation.
    fn fit(&self, c: usize) -> [f32; ORDER] {
        let frames = &self.frames[self.next - self.context..self.next];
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
