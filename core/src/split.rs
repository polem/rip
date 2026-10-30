//! Finds a side's tracks in its silences: the lead-in and lead-out grooves, and the gaps between songs.

use crate::album::Track;
use crate::levels::{LEVELS_PER_SECOND, Level};

const MIN_GAP_SECONDS: usize = 1;
const MIN_TRACK_SECONDS: usize = 30;
/// Groove noise kept before the first and after the last sound, so neither is clipped.
const MARGIN_LEVELS: usize = LEVELS_PER_SECOND as usize / 2;
/// Below it, nothing was playing: not the record's surface noise.
const DIGITAL_SILENCE_DB: f32 = -90.0;

/// The tracks of a side summarised by `levels`, a level per `window` frames, `frames` long; `count` when the
/// sleeve says how many there are.
pub fn tracks(levels: &[Level], window: u64, frames: u64, count: Option<usize>) -> Vec<Track> {
    if levels.is_empty() {
        return Vec::new();
    }
    // The last level's window is whole: the frames after it end the side.
    let track = |start: usize, end: usize| Track {
        start: start as u64 * window,
        end: if end == levels.len() {
            frames
        } else {
            end as u64 * window
        },
        title: String::new(),
    };
    let db = median5(
        &levels
            .iter()
            .map(|l| 20.0 * l.rms.max(1e-9).log10())
            .collect::<Vec<_>>(),
    );
    let Some((threshold, first, last)) = threshold(&db).and_then(|threshold| {
        let first = db.iter().position(|&d| d >= threshold)?;
        Some((threshold, first, db.iter().rposition(|&d| d >= threshold)?))
    }) else {
        return vec![track(0, levels.len())];
    };

    let mut gaps = Vec::new();
    let mut quiet_since = None;
    for (i, &d) in db.iter().enumerate().take(last + 1).skip(first) {
        match (d < threshold, quiet_since) {
            (true, None) => quiet_since = Some(i),
            (false, Some(start)) => {
                gaps.push(start..i);
                quiet_since = None;
            }
            _ => {}
        }
    }
    gaps.sort_by_key(|g| std::cmp::Reverse(g.len()));

    let min_track = MIN_TRACK_SECONDS * LEVELS_PER_SECOND as usize;
    let mut cuts: Vec<usize> = Vec::new();
    for gap in gaps {
        let cut = (gap.start + gap.end) / 2;
        let fits = match count {
            Some(count) => cuts.len() + 1 < count,
            None => {
                gap.len() >= MIN_GAP_SECONDS * LEVELS_PER_SECOND as usize
                    && cuts
                        .iter()
                        .chain(&[first, last])
                        .all(|&c| c.abs_diff(cut) >= min_track)
            }
        };
        if fits {
            cuts.push(cut);
        }
    }
    cuts.sort_unstable();

    let start = first.saturating_sub(MARGIN_LEVELS);
    let end = (last + 1 + MARGIN_LEVELS).min(levels.len());
    let bounds: Vec<usize> = std::iter::once(start)
        .chain(cuts)
        .chain(std::iter::once(end))
        .collect();
    bounds.windows(2).map(|b| track(b[0], b[1])).collect()
}

/// A third of the way from the record's surface noise to its music: none when there is no music.
fn threshold(db: &[f32]) -> Option<f32> {
    let mut heard: Vec<f32> = db
        .iter()
        .copied()
        .filter(|&d| d > DIGITAL_SILENCE_DB)
        .collect();
    if heard.is_empty() {
        return None;
    }
    heard.sort_by(f32::total_cmp);
    let floor = heard[heard.len() / 50];
    let loud = heard[heard.len() * 9 / 10];
    Some(floor + ((loud - floor) / 3.0).max(6.0))
}

/// Each level the median of the five around it: a click in a gap does not split it.
fn median5(db: &[f32]) -> Vec<f32> {
    (0..db.len())
        .map(|i| {
            let mut around: Vec<f32> = db[i.saturating_sub(2)..(i + 3).min(db.len())].to_vec();
            around.sort_by(f32::total_cmp);
            around[around.len() / 2]
        })
        .collect()
}
