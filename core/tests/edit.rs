use rip_core::levels::quietest;
use rip_core::{Album, BeatGrid, Level, Side, Track};

/// A side at 10 frames a second of tracks between `bounds`, in seconds, titled by their place.
fn side(bounds: &[(u64, u64)]) -> Side {
    Side {
        file: "side-a.wav".to_string(),
        rate: 10,
        frames: 1000,
        tracks: (bounds.iter().enumerate())
            .map(|(i, &(start, end))| Track {
                start: start * 10,
                end: end * 10,
                title: format!("Song {}", i + 1),
                ..Track::default()
            })
            .collect(),
        speed: None,
        music: Vec::new(),
    }
}

fn bounds(side: &Side) -> Vec<(u64, u64)> {
    side.tracks.iter().map(|t| (t.start, t.end)).collect()
}

#[test]
fn a_cut_moves_both_tracks_bounds_but_leaves_each_at_least_a_second() {
    let mut side = side(&[(0, 30), (30, 60)]);

    side.move_cut(0, 400).unwrap();
    assert_eq!(bounds(&side), [(0, 400), (400, 600)]);

    side.move_cut(0, 5000).unwrap();
    assert_eq!(bounds(&side), [(0, 590), (590, 600)]);

    side.move_cut(0, 0).unwrap();
    assert_eq!(bounds(&side), [(0, 10), (10, 600)]);
}

#[test]
fn a_cut_across_a_removed_track_does_not_move() {
    let mut side = side(&[(0, 30), (30, 40), (40, 60)]);
    side.remove_track(1).unwrap();

    assert!(side.move_cut(0, 350).is_err());
}

#[test]
fn trimming_moves_the_lead_in_and_out_but_never_past_the_side_or_a_neighbour() {
    let mut side = side(&[(5, 30), (30, 90)]);

    side.trim(0, Some(20), None).unwrap();
    side.trim(1, None, Some(950)).unwrap();
    assert_eq!(bounds(&side), [(20, 300), (300, 950)]);

    side.trim(1, Some(100), Some(5000)).unwrap();
    assert_eq!(bounds(&side), [(20, 300), (300, 1000)]);
}

#[test]
fn removing_a_track_keeps_the_others_frames_and_titles_and_renumbers_them() {
    let mut side = side(&[(0, 30), (30, 35), (35, 60)]);

    side.remove_track(1).unwrap();

    assert_eq!(bounds(&side), [(0, 300), (350, 600)]);
    let album = Album {
        sides: vec![side],
        ..Album::default()
    };
    let named: Vec<_> = (album.exports().iter())
        .map(|e| e.name.trim_end_matches(".flac").to_string())
        .collect();
    assert_eq!(named, ["A1 - Song 1", "A2 - Song 3"]);
}

#[test]
fn a_side_keeps_its_last_track() {
    let mut side = side(&[(0, 60)]);

    assert!(side.remove_track(0).is_err());
}

#[test]
fn a_handle_snaps_5_ms_before_the_nearest_beat_of_the_track_it_is_in() {
    let track = |start: u64, end: u64, bpm: f64, downbeat: u64| Track {
        start,
        end,
        grid: Some(BeatGrid { bpm, downbeat }),
        ..Track::default()
    };
    let side = Side {
        file: "side-a.wav".to_string(),
        rate: 1000,
        frames: 60_000,
        tracks: vec![
            track(0, 30_000, 120.0, 250),
            track(30_000, 60_000, 100.0, 30_100),
        ],
        speed: None,
        music: Vec::new(),
    };

    assert_eq!(side.beat_near(1180), 1245);
    assert_eq!(side.beat_near(30_440), 30_695);
}

#[test]
fn a_cut_snaps_to_the_quietest_level_within_three_seconds() {
    let mut levels = vec![
        Level {
            rms: 0.5,
            peak: 0.5
        };
        200
    ];
    levels[130] = Level {
        rms: 0.01,
        peak: 0.02,
    };
    levels[20] = Level {
        rms: 0.001,
        peak: 0.001,
    };

    assert_eq!(quietest(&levels, 10, 1000), 1305);
}

#[test]
fn a_cut_already_in_a_gap_stays_where_it_is() {
    let mut levels = vec![
        Level {
            rms: 0.5,
            peak: 0.5
        };
        200
    ];
    levels[90..130].fill(Level {
        rms: 0.01,
        peak: 0.01,
    });
    levels[125].rms = 0.0099;

    assert_eq!(quietest(&levels, 10, 1000), 1005);
}
