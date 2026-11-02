use rip_core::speed::check;
use rip_core::{Side, Track};

/// A side at 8 kHz of `tracks`, one after the other.
fn side(tracks: Vec<Track>) -> Side {
    Side {
        file: "side-a.wav".to_string(),
        rate: 8000,
        frames: tracks.last().unwrap().end,
        tracks,
        speed: None,
        music: Vec::new(),
    }
}

/// A track of `seconds` measured from frame `start` at 8 kHz.
fn track(start: u64, seconds: u64) -> Track {
    Track {
        start,
        end: start + seconds * 8000,
        ..Track::default()
    }
}

#[test]
fn a_side_40_cents_sharp_plays_2_3_percent_fast_without_a_warning() {
    let side = side(vec![
        Track {
            tuning_cents: Some(40.0),
            bpm: Some(126.9),
            ..track(0, 300)
        },
        Track {
            tuning_cents: Some(40.0),
            bpm: Some(122.8),
            ..track(2_400_000, 300)
        },
        Track {
            tuning_cents: Some(41.0),
            ..track(4_800_000, 300)
        },
    ]);

    let speed = check(&side).unwrap();

    assert!((speed.ratio - 1.0234).abs() < 0.0005, "{speed:?}");
    assert_eq!(speed.warning(0), None);
    assert!(!speed.wrong_rpm);
}

#[test]
fn a_45_played_at_33_is_flagged_from_its_release_durations() {
    let side = side(vec![
        Track {
            release_seconds: Some(240),
            ..track(0, 324)
        },
        Track {
            release_seconds: Some(200),
            ..track(2_592_000, 270)
        },
    ]);

    let speed = check(&side).unwrap();

    assert!(speed.wrong_rpm, "{speed:?}");
    assert_eq!(
        speed.warning(0).as_deref(),
        Some("Side A was likely played at 33 instead of 45")
    );
}

#[test]
fn a_correctly_tuned_side_gives_no_warning() {
    let side = side(vec![
        Track {
            tuning_cents: Some(1.0),
            bpm: Some(124.0),
            release_seconds: Some(300),
            ..track(0, 301)
        },
        Track {
            tuning_cents: Some(-2.0),
            bpm: Some(128.0),
            release_seconds: Some(240),
            ..track(2_408_000, 240)
        },
    ]);

    let speed = check(&side).unwrap();

    assert_eq!(speed.warning(0), None, "{speed:?}");
    assert!(speed.confidence > 0.8, "{speed:?}");
}

#[test]
fn a_side_lasting_a_quarter_longer_than_its_release_is_warned_about() {
    let side = side(vec![
        Track {
            release_seconds: Some(240),
            ..track(0, 300)
        },
        Track {
            release_seconds: Some(200),
            ..track(2_400_000, 250)
        },
    ]);

    let speed = check(&side).unwrap();

    assert!(!speed.wrong_rpm, "{speed:?}");
    assert_eq!(
        speed.warning(1).as_deref(),
        Some("Side B lasts 25 % longer than the release says: check the speed or the split")
    );
}
