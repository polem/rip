//! Finds a side's locked groove: the needle looping at its end, the same crackle every turn, quiet in between.

use crate::levels::{LEVELS_PER_SECOND, Level, MUSIC, db, quantile};

/// A turn at 33⅓ and at 45 rpm, in seconds.
const TURNS: [f32; 2] = [1.8, 4.0 / 3.0];
/// How far off a turntable's speed may be.
const SPEED_ERROR: f32 = 0.02;
/// Turns heard before the groove is known to be locked.
const TURNS_HEARD: f32 = 4.0;
/// How alike a turn is to the next, by its crests and by its groove noise: 0.9 to 1 within a real locked groove; at
/// most 0.55 within music, and 0.8 between songs, where a scratch across the record clicks every turn too.
const LIKENESS: f32 = 0.9;
/// How far over its median a level of the groove noise counts: a scratch's click every turn is no likeness of it.
const NOISE_DB: f32 = 3.0;
/// How far below the loudest second heard a locked groove's RMS stays: 20 dB. A loud beat a turn long is not one.
const QUIET: f32 = 0.1;

/// Watches a side's levels as they come for its locked groove.
#[derive(Default)]
pub struct LockedGroove {
    /// The loudest second heard as of each level, the median of its levels' RMS.
    loud: Vec<f32>,
    start: Option<usize>,
}

impl LockedGroove {
    /// The level where the locked groove of a side began, once it turned `TURNS_HEARD` times by the last of
    /// `levels`, one more than at the last call; `music` the classifier's probability of music in each second,
    /// maybe none, which must be low.
    pub fn push(&mut self, levels: &[Level], music: &[f32]) -> Option<usize> {
        let per_second = LEVELS_PER_SECOND as usize;
        let second = levels.len().checked_sub(per_second).map(|s| &levels[s..]);
        let loudest = self.loud.last().copied().unwrap_or(0.0);
        self.loud.push(second.map_or(loudest, |s| {
            loudest.max(quantile(s.iter().map(|l| l.rms), 0.5))
        }));
        if self.start.is_some() {
            return self.start;
        }
        self.start = TURNS.iter().find_map(|&turn| {
            let turn = turn * LEVELS_PER_SECOND as f32;
            let from = levels
                .len()
                .checked_sub((turn * TURNS_HEARD).round() as usize)?;
            let window = &levels[from..];
            let seconds = from / per_second..(levels.len() / per_second).min(music.len());
            let heard_music = !seconds.is_empty()
                && music[seconds.clone()].iter().sum::<f32>() / seconds.len() as f32 >= MUSIC;
            // Music must come before: a lead-in groove, however quiet, is not a locked one. Four levels in five:
            // a turn's click or crackle is louder.
            let quiet = self.loud[from] * QUIET;
            if heard_music || quantile(window.iter().map(|l| l.rms), 0.8) > quiet {
                return None;
            }
            // The music's last levels, half a turn at most, may be in the window: the groove starts after them.
            let begins = window.iter().position(|l| l.rms <= quiet)?;
            if begins as f32 > turn / 2.0 {
                return None;
            }
            // Peaks over RMS: a click stands out of the groove's hiss, a fade or a steady passage does not.
            let crests = widened(window.iter().map(|l| db(l.peak / l.rms.max(1e-9))));
            // The groove's noise between its clicks: the same every turn when locked, another groove's otherwise.
            let ceiling = quantile(window.iter().map(|l| db(l.rms)), 0.5) + NOISE_DB;
            let noise = widened(window.iter().map(|l| db(l.rms).min(ceiling)));
            let lags = (turn * (1.0 - SPEED_ERROR)).floor() as usize
                ..=(turn * (1.0 + SPEED_ERROR)).ceil() as usize;
            let alike = lags.map(|lag| {
                let clicks = likeness(&crests[..crests.len() - lag], &crests[lag..]);
                clicks.min(likeness(&noise[..noise.len() - lag], &noise[lag..]))
            });
            (alike.fold(0.0, f32::max) >= LIKENESS).then_some(from + begins)
        });
        self.start
    }
}

/// Each value the greatest of the five around it: a turn of 35.6 levels, at 1 % fast, falls a level early one turn in
/// two, and would not be alike.
fn widened(values: impl Iterator<Item = f32>) -> Vec<f32> {
    let values: Vec<f32> = values.collect();
    (0..values.len())
        .map(|i| {
            values[i.saturating_sub(2)..(i + 3).min(values.len())]
                .iter()
                .fold(f32::MIN, |a, &b| a.max(b))
        })
        .collect()
}

/// Where the locked groove of the side summarised by `levels` began, if it has one.
pub fn locked_groove(levels: &[Level], music: &[f32]) -> Option<usize> {
    let mut groove = LockedGroove::default();
    (1..=levels.len()).find_map(|n| groove.push(&levels[..n], music))
}

/// The correlation of `a` and `b`, as long as each other: 1 when one is the other, louder or quieter.
fn likeness(a: &[f32], b: &[f32]) -> f32 {
    let mean = |x: &[f32]| x.iter().sum::<f32>() / x.len() as f32;
    let (ma, mb) = (mean(a), mean(b));
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        ab += (x - ma) * (y - mb);
        aa += (x - ma) * (x - ma);
        bb += (y - mb) * (y - mb);
    }
    if aa == 0.0 || bb == 0.0 {
        0.0
    } else {
        ab / (aa * bb).sqrt()
    }
}
