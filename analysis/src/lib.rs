//! A track's tempo and beat grid, key and tuning, from its frames pushed as they are read.

mod key;
mod tempo;

pub use key::Key;
pub use tempo::Grid;

use key::Pitch;
use tempo::Onsets;

#[derive(Clone, Debug, PartialEq)]
pub struct Analysis {
    pub grid: Option<Grid>,
    pub key: Option<Key>,
    /// How far the notes sit from A440's equal-tempered grid, −50 to +50: sharp when positive.
    pub tuning_cents: Option<f32>,
}

pub struct Analyser {
    mono: Vec<f32>,
    onsets: Onsets,
    pitch: Pitch,
}

impl Analyser {
    pub fn new(rate: u32) -> Self {
        Self {
            mono: Vec::new(),
            onsets: Onsets::new(rate),
            pitch: Pitch::new(rate),
        }
    }

    pub fn push(&mut self, frames: &[[f32; 2]]) {
        self.mono.clear();
        self.mono.extend(frames.iter().map(|[l, r]| (l + r) / 2.0));
        self.onsets.push(&self.mono);
        self.pitch.push(&self.mono);
    }

    pub fn finish(self) -> Analysis {
        Analysis {
            grid: self.onsets.grid(),
            key: self.pitch.key(),
            tuning_cents: self.pitch.tuning_cents(),
        }
    }
}
