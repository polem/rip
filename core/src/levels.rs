/// Levels summarise a side twenty times a second: enough to find its silences and draw it.
pub const LEVELS_PER_SECOND: u32 = 20;

/// Levels measure a side above it: its turntable's rumble and an idle input's mains hum are below, and fill a
/// record's gaps 20 dB over its groove noise.
pub const HIGH_PASS_HZ: f32 = 150.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Level {
    pub rms: f32,
    pub peak: f32,
}

/// Frames summarised by one level.
pub fn window(rate: u32) -> u64 {
    u64::from(rate / LEVELS_PER_SECOND)
}

/// Turns frames, as they come, into levels of their sound above `HIGH_PASS_HZ`.
pub struct Meter {
    window: u64,
    frames: u64,
    squares: f64,
    peak: f32,
    high_pass: HighPass,
    /// Each channel's loudest sample since they were last taken, whatever its pitch.
    peaks: [f32; 2],
}

impl Meter {
    pub fn new(rate: u32) -> Self {
        Self {
            window: window(rate),
            frames: 0,
            squares: 0.0,
            peak: 0.0,
            high_pass: HighPass::new(rate, HIGH_PASS_HZ),
            peaks: [0.0; 2],
        }
    }

    pub fn push(&mut self, frames: &[[f32; 2]], levels: &mut Vec<Level>) {
        for &frame in frames {
            let [left, right] = &mut self.peaks;
            *left = left.max(frame[0].abs());
            *right = right.max(frame[1].abs());
            let [l, r] = self.high_pass.next(frame);
            self.squares += f64::from(l * l + r * r);
            self.peak = self.peak.max(l.abs()).max(r.abs());
            self.frames += 1;
            if self.frames == self.window {
                let rms = (self.squares / (2 * self.frames) as f64).sqrt() as f32;
                levels.push(Level {
                    rms,
                    peak: self.peak,
                });
                (self.frames, self.squares, self.peak) = (0, 0.0, 0.0);
            }
        }
    }

    pub fn take_peaks(&mut self) -> [f32; 2] {
        std::mem::take(&mut self.peaks)
    }
}

/// Two first-order high-pass filters in a row, on each channel.
struct HighPass {
    a: f32,
    input: [[f32; 2]; 2],
    output: [[f32; 2]; 2],
}

impl HighPass {
    fn new(rate: u32, hz: f32) -> Self {
        let rc = 1.0 / (std::f32::consts::TAU * hz);
        Self {
            a: rc / (rc + 1.0 / rate as f32),
            input: [[0.0; 2]; 2],
            output: [[0.0; 2]; 2],
        }
    }

    fn next(&mut self, mut frame: [f32; 2]) -> [f32; 2] {
        for (input, output) in self.input.iter_mut().zip(&mut self.output) {
            for c in 0..2 {
                output[c] = self.a * (output[c] + frame[c] - input[c]);
                input[c] = frame[c];
                frame[c] = output[c];
            }
        }
        frame
    }
}

/// How far a cut snaps to silence, in levels.
const SNAP_LEVELS: usize = 3 * LEVELS_PER_SECOND as usize;

/// The middle of the quietest level within three seconds of `frame`, the nearest among those within a decibel of
/// it: a cut dropped in a gap stays put rather than jumping to its faintest crackle.
pub fn quietest(levels: &[Level], window: u64, frame: u64) -> u64 {
    let Some(last) = levels.len().checked_sub(1) else {
        return frame;
    };
    let at = ((frame / window) as usize).min(last);
    let around = at.saturating_sub(SNAP_LEVELS)..=(at + SNAP_LEVELS).min(last);
    let quietest = levels[around.clone()]
        .iter()
        .map(|l| l.rms)
        .fold(f32::MAX, f32::min);
    let near = (around.filter(|&i| levels[i].rms <= quietest * 1.122))
        .min_by_key(|&i| i.abs_diff(at))
        .unwrap();
    near as u64 * window + window / 2
}

/// The loudest peak in each of `buckets` slices of a side, to draw it.
pub fn overview(levels: &[Level], buckets: usize) -> Vec<f32> {
    if levels.is_empty() || buckets == 0 {
        return Vec::new();
    }
    (0..buckets)
        .map(|b| {
            let from = b * levels.len() / buckets;
            let to = ((b + 1) * levels.len() / buckets).max(from + 1);
            levels[from..to].iter().map(|l| l.peak).fold(0.0, f32::max)
        })
        .collect()
}

/// Below it a level is silence: a lead-out groove's noise, never music. Fixed, as the side's own threshold needs
/// the whole side: a noisy pressing or a faint input then keeps recording rather than stopping short.
pub const SILENCE_DB: f32 = -50.0;

/// How long a recording has been silent since music was heard: a second of it, so that a needle drop is not.
#[derive(Default)]
pub struct Silence {
    /// The last five levels' RMS: their median ignores a click, as a lead-out groove makes every turn.
    recent: [f32; 5],
    pushed: usize,
    heard: u32,
    /// Levels heard in a row: under a second, the needle's crackle in a silence.
    loud: u32,
    silent: u32,
}

impl Silence {
    /// The levels silent in a row up to `level`, crackles under a second within them: none until music was heard.
    pub fn push(&mut self, level: Level) -> u32 {
        self.recent[self.pushed % 5] = level.rms;
        self.pushed += 1;
        let mut sorted = self.recent;
        sorted.sort_by(f32::total_cmp);
        if 20.0 * sorted[2].max(1e-9).log10() < SILENCE_DB {
            if self.loud < LEVELS_PER_SECOND {
                self.silent += self.loud;
            }
            self.silent += 1;
            self.loud = 0;
        } else {
            self.heard += 1;
            self.loud += 1;
            if self.loud >= LEVELS_PER_SECOND {
                self.silent = 0;
            }
        }
        if self.heard >= LEVELS_PER_SECOND && self.loud == 0 {
            self.silent
        } else {
            0
        }
    }
}

/// Below it a second of a side is not music, by the host's sound classifier: its confidence over three seconds
/// centred on it. On a real lead-out it stayed under 0.44, its mean at 0.25, and within the music it fell below
/// 0.5 for a second at most.
pub const MUSIC: f32 = 0.4;

/// Above it for two seconds in a row, the classifier surely hears music: it gave 0.47 to 0.52 for an idle input's
/// mains hum, and 0.8 to 0.97 for a record's music.
pub const SURE_MUSIC: f32 = 0.6;

/// Whether `music`, a probability per second, surely heard music.
pub fn music_heard(music: &[f32]) -> bool {
    music.windows(2).any(|w| w.iter().all(|&p| p >= SURE_MUSIC))
}

/// Whether `music`, a probability per second, surely heard music and then nine in ten of its last `seconds` were
/// not: a beat-only intro, at 0.1 to 0.4, never ends a side that has not begun.
pub fn music_ended(music: &[f32], seconds: usize) -> bool {
    let Some(last) = music.len().checked_sub(seconds) else {
        return false;
    };
    let low = music[last..].iter().filter(|&&p| p < MUSIC).count();
    music_heard(&music[..last]) && low >= seconds * 9 / 10
}

/// The value below which `q` of `values`, none empty, are.
pub(crate) fn quantile(values: impl Iterator<Item = f32>, q: f32) -> f32 {
    let mut values: Vec<f32> = values.collect();
    values.sort_by(f32::total_cmp);
    values[((values.len() - 1) as f32 * q) as usize]
}

pub(crate) fn db(amplitude: f32) -> f32 {
    20.0 * amplitude.max(1e-9).log10()
}
