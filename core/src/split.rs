//! Finds a side's tracks in its silences: the lead-in and lead-out grooves, and the gaps between songs.

use std::ops::Range;

use crate::album::Track;
use crate::levels::{LEVELS_PER_SECOND, Level, MUSIC};
use crate::locked_groove::locked_groove;

const MIN_GAP_SECONDS: usize = 1;
const MIN_TRACK_SECONDS: usize = 30;
/// How far from where the expected lengths put it a cut is looked for.
const SEARCH_SECONDS: usize = 8;
/// Groove noise kept around every track's sound, so neither its attack nor its fade is clipped.
const MARGIN_LEVELS: usize = LEVELS_PER_SECOND as usize / 2;
/// Below it, nothing was playing: not the record's surface noise.
const DIGITAL_SILENCE_DB: f32 = -90.0;
/// The classifier's window: a shorter gap never fills one, so its probability of music cannot dip.
const CLASSIFIED_GAP_SECONDS: usize = 3;

/// The tracks of a side summarised by `levels`, a level per `window` frames, `frames` long; `count` when the
/// sleeve says how many there are. With `music`, a probability per second, a quiet passage still heard as music is
/// no gap between songs.
pub fn tracks(
    levels: &[Level],
    window: u64,
    frames: u64,
    count: Option<usize>,
    music: &[f32],
) -> Vec<Track> {
    split(levels, window, frames, music, |_, first, last, mut gaps| {
        if count.is_none() {
            gaps.retain(|gap| !played(gap, music));
        }
        gaps.sort_by_key(|g| std::cmp::Reverse(g.len()));
        let min_track = MIN_TRACK_SECONDS * LEVELS_PER_SECOND as usize;
        let mut cuts: Vec<Range<usize>> = Vec::new();
        for gap in gaps {
            let fits = match count {
                Some(count) => cuts.len() + 1 < count,
                None => {
                    gap.len() >= MIN_GAP_SECONDS * LEVELS_PER_SECOND as usize
                        && (cuts.iter().map(middle))
                            .chain([first, last])
                            .all(|c| c.abs_diff(middle(&gap)) >= min_track)
                }
            };
            if fits {
                cuts.push(without_silence(&gap));
            }
        }
        cuts
    })
}

/// The tracks of a side as `tracks` finds them, cut near where the lengths in `seconds` put each one's end: at the
/// nearest gap, else, for songs blended into each other, at the quietest moment around it. A side recorded so far is
/// cut only where it was recorded around.
pub fn timed_tracks(
    levels: &[Level],
    window: u64,
    frames: u64,
    seconds: &[u32],
    music: &[f32],
) -> Vec<Track> {
    split(levels, window, frames, music, |db, first, last, gaps| {
        let per_second = LEVELS_PER_SECOND as f32;
        let expected = seconds.iter().sum::<u32>() as f32 * per_second;
        // A side played a little fast or slow; further off, 33 for 45 maybe, which the speed check reports.
        let stretch = Some((last + 1 - first) as f32 / expected)
            .filter(|s| (0.9..=1.1).contains(s))
            .unwrap_or(1.0);
        let reach = SEARCH_SECONDS * LEVELS_PER_SECOND as usize;
        let mut cuts: Vec<Range<usize>> = Vec::new();
        let mut elapsed = 0;
        for &length in &seconds[..seconds.len().saturating_sub(1)] {
            elapsed += length;
            let at = first + (elapsed as f32 * per_second * stretch) as usize;
            // Not recorded yet around where it falls: the track holds the rest.
            if at + reach >= db.len() {
                break;
            }
            let after = cuts.last().map_or(first, |c| c.end) + 1;
            let around = at.saturating_sub(reach).max(after)..(at + reach).min(last) + 1;
            let gap = (gaps.iter())
                .filter(|g| around.contains(&middle(g)))
                .min_by_key(|g| middle(g).abs_diff(at));
            let cut = match gap {
                Some(gap) => without_silence(gap),
                None => {
                    let Some(quietest) = around.clone().min_by(|&a, &b| {
                        db[a]
                            .total_cmp(&db[b])
                            .then(a.abs_diff(at).cmp(&b.abs_diff(at)))
                    }) else {
                        break;
                    };
                    quietest..quietest
                }
            };
            cuts.push(cut);
        }
        cuts
    })
}

/// The side's tracks between the cuts that `cut` picks from its levels in dB, its first and last sound and the
/// gaps between, in order: each cut a stretch belonging to neither track. Its locked groove is no sound of it.
fn split(
    levels: &[Level],
    window: u64,
    frames: u64,
    music: &[f32],
    cut: impl FnOnce(&[f32], usize, usize, Vec<Range<usize>>) -> Vec<Range<usize>>,
) -> Vec<Track> {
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
        ..Track::default()
    };
    let db = db(levels);
    let lead_out = locked_groove(levels, music).unwrap_or(db.len());
    let Some((threshold, first, last)) = threshold(&db).and_then(|threshold| {
        let sound = |&i: &usize| db[i] >= threshold;
        let first = (0..lead_out).find(sound)?;
        Some((threshold, first, (0..lead_out).rfind(sound)?))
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
    let mut cuts = cut(&db, first, last, gaps);
    cuts.sort_unstable_by_key(|c| c.start);

    let start = first.saturating_sub(MARGIN_LEVELS);
    let end = (last + 1 + MARGIN_LEVELS).min(levels.len());
    let starts = std::iter::once(start).chain(cuts.iter().map(|c| c.end));
    let ends = cuts.iter().map(|c| c.start).chain(std::iter::once(end));
    let mut tracks: Vec<Track> = (starts.zip(ends))
        .map(|(start, end)| track(start, end))
        .collect();
    tighten(levels, window, &mut tracks);
    tracks
}

/// Moves each track's start to its first sound and its end to its last, with `MARGIN_LEVELS` of groove noise
/// kept, never past where they were: its cut and title stay.
pub fn tighten(levels: &[Level], window: u64, tracks: &mut [Track]) {
    let db = db(levels);
    let Some(threshold) = threshold(&db) else {
        return;
    };
    for track in tracks {
        let span =
            (track.start / window) as usize..(track.end.div_ceil(window) as usize).min(db.len());
        let heard = |&i: &usize| db[i] >= threshold;
        let (Some(first), Some(last)) = (span.clone().find(heard), span.clone().rfind(heard))
        else {
            continue;
        };
        track.start = track
            .start
            .max(first.saturating_sub(MARGIN_LEVELS) as u64 * window);
        track.end = track.end.min((last + 1 + MARGIN_LEVELS) as u64 * window);
    }
}

/// The levels in dBFS, each the median of the five around it.
fn db(levels: &[Level]) -> Vec<f32> {
    median5(
        &levels
            .iter()
            .map(|l| 20.0 * l.rms.max(1e-9).log10())
            .collect::<Vec<_>>(),
    )
}

/// Whether a gap long enough for the classifier to judge stayed music throughout, a second around it included.
fn played(gap: &Range<usize>, music: &[f32]) -> bool {
    let per_second = LEVELS_PER_SECOND as usize;
    let seconds =
        (gap.start / per_second).saturating_sub(1)..(gap.end / per_second + 2).min(music.len());
    gap.len() >= CLASSIFIED_GAP_SECONDS * per_second
        && !seconds.is_empty()
        && music[seconds].iter().all(|&p| p >= MUSIC)
}

fn middle(gap: &Range<usize>) -> usize {
    (gap.start + gap.end) / 2
}

/// The gap's silence, which belongs to neither track.
fn without_silence(gap: &Range<usize>) -> Range<usize> {
    (gap.start + MARGIN_LEVELS).min(middle(gap))
        ..gap.end.saturating_sub(MARGIN_LEVELS).max(middle(gap))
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
