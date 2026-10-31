//! Finds a side's tracks in its silences: the lead-in and lead-out grooves, and the gaps between songs.

use std::ops::Range;

use crate::album::Track;
use crate::levels::{LEVELS_PER_SECOND, Level, MUSIC};
use crate::locked_groove::locked_groove;

const MIN_GAP_SECONDS: usize = 1;
const MIN_TRACK_SECONDS: usize = 30;
/// How far from where the expected lengths put it songs blended into each other are cut.
const SEARCH_SECONDS: usize = 8;
/// Groove noise kept before a track's first sound: its attack whole, hardly any hiss.
const LEAD_LEVELS: usize = 3;
/// Kept after its last sound, once it faded into the groove noise.
const TAIL_LEVELS: usize = LEVELS_PER_SECOND as usize / 2;
/// How far over the side's groove noise a fade's tail or a slow attack is still heard.
const AUDIBLE_DB: f32 = 3.0;
/// The shortest music: a needle's crackle between songs is shorter, a song's beat steadier.
const MIN_SOUND_SECONDS: usize = 3;
/// Below it, nothing was playing: not the record's surface noise.
const DIGITAL_SILENCE_DB: f32 = -90.0;
/// The classifier's window: a shorter gap never fills one, so its probability of music cannot dip.
const CLASSIFIED_GAP_SECONDS: usize = 3;

/// The tracks of a side summarised by `levels`, a level per `window` frames, `frames` long; `count` at most when
/// the sleeve says how many there are. With `music`, a probability per second, a quiet passage still heard as music
/// is no gap between songs.
pub fn tracks(
    levels: &[Level],
    window: u64,
    frames: u64,
    count: Option<usize>,
    music: &[f32],
) -> Vec<Track> {
    split(levels, window, frames, music, |_, first, last, mut gaps| {
        gaps.retain(|gap| !played(gap, music));
        gaps.sort_by_key(|g| std::cmp::Reverse(g.len()));
        let min_track = MIN_TRACK_SECONDS * LEVELS_PER_SECOND as usize;
        let mut cuts: Vec<Range<usize>> = Vec::new();
        for gap in gaps {
            let fits = match count {
                Some(count) => cuts.len() + 1 < count,
                None => gap.len() >= MIN_GAP_SECONDS * LEVELS_PER_SECOND as usize,
            } && (cuts.iter().map(middle))
                .chain([first, last])
                .all(|c| c.abs_diff(middle(&gap)) >= min_track);
            if fits {
                cuts.push(gap);
            }
        }
        cuts
    })
}

/// The tracks of a side as `tracks` finds them, the lengths in `seconds` telling which gap ends each: the one
/// nearest where its length puts its end, past half of it and before half of the next, however wrong the sleeve.
/// The tracks of unknown length share what the known ones leave of the side. Songs blended into each other, with no
/// gap there, are cut at the quietest moment around it once both are heard and both lengths known. A side recorded
/// so far is cut only where it was recorded around.
pub fn timed_tracks(
    levels: &[Level],
    window: u64,
    frames: u64,
    seconds: &[Option<u32>],
    music: &[f32],
) -> Vec<Track> {
    split(
        levels,
        window,
        frames,
        music,
        |db, first, last, mut gaps| {
            gaps.retain(|gap| !played(gap, music));
            let per_second = LEVELS_PER_SECOND as f32;
            let known = seconds.iter().flatten().sum::<u32>();
            let unknown = seconds.iter().filter(|s| s.is_none()).count() as u32;
            let heard = (last + 1 - first) as u32 / LEVELS_PER_SECOND;
            let shared =
                (heard.saturating_sub(known) / unknown.max(1)).max(MIN_TRACK_SECONDS as u32);
            let known_at = |track: usize| seconds[track].is_some();
            let seconds: Vec<u32> = seconds.iter().map(|s| s.unwrap_or(shared)).collect();
            let expected = seconds.iter().sum::<u32>() as f32 * per_second;
            // A side played a little fast or slow; further off, 33 for 45 maybe, which the speed check reports.
            let stretch = Some((last + 1 - first) as f32 / expected)
                .filter(|s| (0.9..=1.1).contains(s))
                .unwrap_or(1.0);
            let length = |track: usize| (seconds[track] as f32 * per_second * stretch) as usize;
            let reach = SEARCH_SECONDS * LEVELS_PER_SECOND as usize;
            let mut cuts: Vec<Range<usize>> = Vec::new();
            let mut from = first;
            for track in 0..seconds.len().saturating_sub(1) {
                let at = from + length(track);
                let around = from + length(track) / 2..at + length(track + 1) / 2;
                let gap = (gaps.iter())
                    .filter(|g| around.contains(&middle(g)))
                    .min_by_key(|g| middle(g).abs_diff(at));
                let cut = match gap {
                    Some(gap) => gap.clone(),
                    // An estimated length, of a side heard so far maybe, puts no cut in the middle of a song.
                    None if around.end <= last && known_at(track) && known_at(track + 1) => {
                        let quietest = (at.saturating_sub(reach).max(from + 1)
                            ..(at + reach).min(last))
                            .min_by(|&a, &b| {
                                (db[a].total_cmp(&db[b])).then(a.abs_diff(at).cmp(&b.abs_diff(at)))
                            })
                            .unwrap_or(at);
                        quietest..quietest
                    }
                    None if around.end <= last => {
                        from = at;
                        continue;
                    }
                    None => break,
                };
                from = cut.end;
                cuts.push(cut);
            }
            cuts
        },
    )
}

/// The side's tracks between the cuts that `cut` picks from its levels in dB, its first and last sound and the
/// gaps between, in order: each cut a stretch of groove noise, which the fade before it and the attack after it
/// may reach into. Its locked groove is no sound of it.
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
    let track = |span: Range<usize>| Track {
        start: span.start as u64 * window,
        // The last level's window is whole: the frames after it end the side.
        end: if span.end == levels.len() {
            frames
        } else {
            span.end as u64 * window
        },
        ..Track::default()
    };
    let lead_out = locked_groove(levels, music).unwrap_or(levels.len());
    let Some((side, first, last)) = Heard::of(levels).and_then(|side| {
        let first = (0..lead_out).find(|&i| side.music[i])?;
        let last = (0..lead_out).rfind(|&i| side.music[i])?;
        Some((side, first, last))
    }) else {
        return vec![track(0..levels.len())];
    };

    let mut gaps = Vec::new();
    let mut quiet_since = None;
    for i in first..=last {
        match (side.music[i], quiet_since) {
            (false, None) => quiet_since = Some(i),
            (true, Some(start)) => {
                gaps.push(start..i);
                quiet_since = None;
            }
            _ => {}
        }
    }
    let mut cuts = cut(&side.db, first, last, gaps);
    cuts.sort_unstable_by_key(|c| c.start);

    // Each track up to the middle of the gaps around it, where its attack and its fade are looked for.
    let bounds: Vec<usize> = std::iter::once(0)
        .chain(cuts.iter().map(middle))
        .chain(std::iter::once(lead_out))
        .collect();
    (bounds.windows(2))
        .map(|b| track(side.heard(b[0]..b[1]).unwrap_or(b[0]..b[1])))
        .collect()
}

/// Moves each track's start to just before its first sound and its end to just after its last has faded, never
/// past where they were: its cut and title stay.
pub fn tighten(levels: &[Level], window: u64, tracks: &mut [Track]) {
    let Some(side) = Heard::of(levels) else {
        return;
    };
    for track in tracks {
        let span = (track.start / window) as usize
            ..(track.end.div_ceil(window) as usize).min(levels.len());
        if let Some(heard) = side.heard(span) {
            track.start = track.start.max(heard.start as u64 * window);
            track.end = track.end.min(heard.end as u64 * window);
        }
    }
}

/// What a side's levels tell of its music over its groove noise, as heard in its lead-in, its gaps and its
/// lead-out.
struct Heard {
    /// The levels in dB, each the median of the five around it.
    db: Vec<f32>,
    /// Whether each level is music: a third of the way from the groove noise to the loud levels, in stretches of
    /// `MIN_SOUND_SECONDS` at least, a beat's silences under `MIN_GAP_SECONDS` within them. The needle's crackle
    /// between songs is shorter.
    music: Vec<bool>,
    /// A level over it is still heard: a fade's tail, a slow attack.
    audible: f32,
}

impl Heard {
    /// None when there is no music.
    fn of(levels: &[Level]) -> Option<Self> {
        let db = db(levels);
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
        let threshold = floor + ((loud - floor) / 3.0).max(6.0);
        let quiet = heard.partition_point(|&d| d < threshold);
        let per_second = LEVELS_PER_SECOND as usize;
        let mut music: Vec<bool> = db.iter().map(|&d| d >= threshold).collect();
        runs(&mut music, false, MIN_GAP_SECONDS * per_second);
        runs(&mut music, true, MIN_SOUND_SECONDS * per_second);
        Some(Self {
            db,
            music,
            audible: heard[quiet / 2] + AUDIBLE_DB,
        })
    }

    /// What of `span` of the side is heard: from just before its first music to just after its last faded, its
    /// attack and its fade followed while over the groove noise. None when it holds no music.
    fn heard(&self, span: Range<usize>) -> Option<Range<usize>> {
        let first = span.clone().find(|&i| self.music[i])?;
        let last = span.clone().rfind(|&i| self.music[i])?;
        let start = (span.start..first)
            .rfind(|&i| self.db[i] < self.audible)
            .map_or(span.start, |i| i + 1);
        let end = (last + 1..span.end)
            .find(|&i| self.db[i] < self.audible)
            .unwrap_or(span.end);
        Some(start.saturating_sub(LEAD_LEVELS).max(span.start)..(end + TAIL_LEVELS).min(span.end))
    }
}

/// Flips the stretches of `value` in `flags` shorter than `levels` between two of the other value.
fn runs(flags: &mut [bool], value: bool, levels: usize) {
    let mut i = 0;
    while i < flags.len() {
        let end = (i..flags.len())
            .find(|&j| flags[j] != flags[i])
            .unwrap_or(flags.len());
        if flags[i] == value && end - i < levels && (value || (i > 0 && end < flags.len())) {
            flags[i..end].fill(!value);
        }
        i = end;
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
