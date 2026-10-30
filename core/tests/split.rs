use rip_core::Level;
use rip_core::split::tracks;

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
    tracks(levels, 1, levels.len() as u64, count)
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

    assert_eq!(bounds, vec![(3.5, 64.5), (66.5, 157.5), (158.5, 204.5)]);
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

    assert_eq!(bounds, vec![(0.0, 60.5), (63.5, 145.0)]);
}

#[test]
fn a_click_in_a_gap_does_not_split_it() {
    let mut levels = side(&[(60, -15.0), (3, -60.0), (60, -15.0)]);
    levels[61 * 20] = Level {
        rms: 0.5,
        peak: 1.0,
    };

    let bounds = bounds_in_seconds(&levels, None);

    assert_eq!(bounds, vec![(0.0, 60.5), (62.5, 123.0)]);
}

#[test]
fn a_side_without_silence_is_one_track() {
    let levels = side(&[(300, -15.0)]);

    let bounds = bounds_in_seconds(&levels, None);

    assert_eq!(bounds, vec![(0.0, 300.0)]);
}
