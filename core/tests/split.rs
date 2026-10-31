use rip_core::Level;
use rip_core::album::Track;
use rip_core::split::{tighten, timed_tracks, tracks};

/// A side at 20 levels a second, from its stretches of `(seconds, dBFS)`.
fn side(stretches: &[(usize, f32)]) -> Vec<Level> {
    stretches
        .iter()
        .flat_map(|&(seconds, db)| {
            let rms = 10f32.powf(db / 20.0);
            std::iter::repeat_n(Level { rms, peak: rms }, seconds * 20)
        })
        .collect()
}

fn bounds_in_seconds(levels: &[Level], count: Option<usize>) -> Vec<(f32, f32)> {
    tracks(levels, 1, levels.len() as u64, count, &[])
        .iter()
        .map(|t| (t.start as f32 / 20.0, t.end as f32 / 20.0))
        .collect()
}

#[test]
fn gaps_between_songs_split_a_side_and_their_silence_is_trimmed_like_its_grooves() {
    let levels = side(&[
        (4, -60.0),
        (60, -15.0),
        (3, -58.0),
        (90, -18.0),
        (2, -60.0),
        (45, -14.0),
        (5, -60.0),
    ]);

    let bounds = bounds_in_seconds(&levels, None);

    assert_eq!(bounds, vec![(3.85, 64.5), (66.85, 157.5), (158.85, 204.5)]);
}

fn timed_bounds_in_seconds(levels: &[Level], seconds: &[Option<u32>]) -> Vec<(f32, f32)> {
    timed_tracks(levels, 1, levels.len() as u64, seconds, &[])
        .iter()
        .map(|t| (t.start as f32 / 20.0, t.end as f32 / 20.0))
        .collect()
}

#[test]
fn a_known_track_count_cuts_at_the_longest_gaps() {
    let levels = side(&[
        (60, -15.0),
        (4, -60.0),
        (40, -15.0),
        (1, -60.0),
        (40, -15.0),
    ]);

    let bounds = bounds_in_seconds(&levels, Some(2));

    assert_eq!(bounds, vec![(0.0, 60.5), (63.85, 145.0)]);
}

#[test]
fn a_click_in_a_gap_does_not_split_it() {
    let mut levels = side(&[(60, -15.0), (3, -60.0), (60, -15.0)]);
    levels[61 * 20] = Level {
        rms: 0.5,
        peak: 1.0,
    };

    let bounds = bounds_in_seconds(&levels, None);

    assert_eq!(bounds, vec![(0.0, 60.5), (62.85, 123.0)]);
}

#[test]
fn a_side_without_silence_is_one_track() {
    let levels = side(&[(300, -15.0)]);

    let bounds = bounds_in_seconds(&levels, None);

    assert_eq!(bounds, vec![(0.0, 300.0)]);
}

#[test]
fn track_lengths_cut_at_the_gap_where_they_end_rather_than_the_longest() {
    let levels = side(&[
        (5, -60.0),
        (100, -15.0),
        (2, -60.0),
        (30, -15.0),
        (4, -60.0),
        (70, -15.0),
        (5, -60.0),
    ]);

    let bounds = timed_bounds_in_seconds(&levels, &[Some(101), Some(105)]);

    assert_eq!(bounds, vec![(4.85, 105.5), (106.85, 211.5)]);
}

#[test]
fn a_track_of_unknown_length_takes_what_the_known_ones_leave_of_the_side() {
    let levels = side(&[
        (5, -60.0),
        (100, -15.0),
        (2, -60.0),
        (30, -15.0),
        (4, -60.0),
        (70, -15.0),
        (5, -60.0),
    ]);

    let bounds = timed_bounds_in_seconds(&levels, &[None, Some(105)]);

    assert_eq!(bounds, vec![(4.85, 105.5), (106.85, 211.5)]);
}

#[test]
fn track_lengths_cut_blended_songs_at_their_quiet_dip() {
    let levels = side(&[
        (10, -60.0),
        (120, -15.0),
        (3, -40.0),
        (100, -15.0),
        (10, -60.0),
    ]);

    let bounds = timed_bounds_in_seconds(&levels, &[Some(121), Some(102)]);

    assert_eq!(bounds, vec![(9.85, 131.0), (131.0, 233.5)]);
}

#[test]
fn track_lengths_still_match_a_side_played_two_percent_fast() {
    let levels = side(&[
        (10, -60.0),
        (292, -15.0),
        (2, -60.0),
        (292, -15.0),
        (2, -60.0),
        (292, -15.0),
        (2, -60.0),
        (13, -15.0),
        (3, -60.0),
        (277, -15.0),
        (10, -60.0),
    ]);

    let bounds = timed_bounds_in_seconds(&levels, &[Some(300), Some(300), Some(300), Some(300)]);

    assert_eq!(
        bounds,
        vec![
            (9.85, 302.5),
            (303.85, 596.5),
            (597.85, 890.5),
            (891.85, 1185.5)
        ]
    );
}

#[test]
fn tightening_leaves_out_the_silence_at_tracks_edges_and_keeps_their_cuts_and_titles() {
    let levels = side(&[(4, -60.0), (60, -15.0), (4, -60.0), (100, -15.0)]);
    let track = |start: u64, end: u64, title: &str| Track {
        start: start * 20,
        end: end * 20,
        title: title.to_string(),
        ..Track::default()
    };
    let mut tracks = vec![
        track(0, 66, "First"),
        track(66, 116, "Second"),
        track(116, 168, "Third"),
    ];

    tighten(&levels, 1, &mut tracks);

    let tightened: Vec<_> = (tracks.iter())
        .map(|t| (t.start as f32 / 20.0, t.end as f32 / 20.0, t.title.as_str()))
        .collect();
    assert_eq!(
        tightened,
        vec![
            (3.85, 64.5, "First"),
            (67.85, 116.0, "Second"),
            (116.0, 168.0, "Third")
        ]
    );
}

#[test]
fn a_quiet_breakdown_heard_as_music_is_no_gap() {
    let levels = side(&[(60, -15.0), (5, -60.0), (60, -15.0)]);

    let bounds = tracks(&levels, 1, levels.len() as u64, None, &[0.9; 125]);

    assert_eq!(bounds.len(), 1);
}

#[test]
fn a_gap_too_short_for_the_classifier_splits_even_heard_as_music() {
    let levels = side(&[(5, -60.0), (60, -15.0), (2, -60.0), (60, -15.0), (5, -60.0)]);

    let bounds = tracks(&levels, 1, levels.len() as u64, None, &[0.9; 132]);

    assert_eq!(bounds.len(), 2);
}

#[test]
fn a_sleeve_length_far_off_still_cuts_at_the_gap_and_never_inside_a_song() {
    let mut levels = side(&[
        (5, -68.0),
        (300, -15.0),
        (2, -45.0),
        (7, -70.0),
        (400, -15.0),
        (3, -70.0),
        (6, -70.0),
    ]);
    // The needle's crackle between songs: a scratch clicking for a fifth of a second.
    for burst in [717 * 20, 720 * 20] {
        levels[burst..burst + 4].fill(Level {
            rms: 0.005,
            peak: 0.05,
        });
    }

    let bounds = timed_bounds_in_seconds(&levels, &[Some(288), Some(320), Some(328)]);

    assert_eq!(bounds, vec![(4.85, 307.5), (313.85, 714.5)]);
}

#[test]
fn a_fade_is_followed_down_to_the_groove_noise() {
    let levels = side(&[
        (5, -70.0),
        (100, -15.0),
        (2, -40.0),
        (2, -55.0),
        (2, -64.0),
        (10, -70.0),
    ]);

    let bounds = bounds_in_seconds(&levels, None);

    assert_eq!(bounds, vec![(4.85, 111.5)]);
}
