use rip_core::{Album, Format, Side, Track};

fn side(file: &str, track: Track) -> Side {
    Side {
        file: file.to_string(),
        rate: 8000,
        frames: 8000,
        tracks: vec![track],
        speed: None,
        music: Vec::new(),
    }
}

#[test]
fn a_track_of_a_double_album_is_numbered_within_its_disc_and_tagged_with_its_release_and_position()
{
    let album = Album {
        artist: "Artist".to_string(),
        title: "Record".to_string(),
        year: "1994".to_string(),
        label: "Label".to_string(),
        catalogue_number: "LBL 1".to_string(),
        barcode: "5012345678900".to_string(),
        country: "UK".to_string(),
        discs: 2,
        discogs_id: Some("123".to_string()),
        musicbrainz_id: Some("mb-1".to_string()),
        cover: Some("cover.jpg".to_string()),
        sides: vec![
            side("side-a.wav", Track::default()),
            side("side-b.wav", Track::default()),
            side(
                "side-c.wav",
                Track {
                    title: "Third".to_string(),
                    artist: "Guest".to_string(),
                    musicbrainz_recording: Some("rec-3".to_string()),
                    ..Track::default()
                },
            ),
            side("side-d.wav", Track::default()),
        ],
        ..Album::default()
    };

    let third = &album.exports()[2];

    let tags: Vec<_> = (third.tags.iter())
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(
        tags,
        [
            ("ARTIST", "Guest"),
            ("ALBUMARTIST", "Artist"),
            ("ALBUM", "Record"),
            ("TITLE", "Third"),
            ("TRACKNUMBER", "1"),
            ("TRACKTOTAL", "2"),
            ("DISCNUMBER", "2"),
            ("DISCTOTAL", "2"),
            ("DATE", "1994"),
            ("LABEL", "Label"),
            ("CATALOGNUMBER", "LBL 1"),
            ("BARCODE", "5012345678900"),
            ("RELEASECOUNTRY", "UK"),
            ("MEDIA", "Vinyl"),
            ("MUSICBRAINZ_ALBUMID", "mb-1"),
            ("MUSICBRAINZ_TRACKID", "rec-3"),
            ("DISCOGS_RELEASE_ID", "123"),
            ("VINYLTRACK", "C"),
        ]
    );
    assert_eq!(third.name, "C - Third.flac");
    assert_eq!(third.cover.as_deref(), Some("cover.jpg"));
}

#[test]
fn the_tracks_of_a_single_disc_are_numbered_across_its_sides() {
    let album = Album {
        sides: vec![
            side("side-a.wav", Track::default()),
            side("side-b.wav", Track::default()),
        ],
        ..Album::default()
    };

    let second = &album.exports()[1];

    let tag = |key: &str| {
        (second.tags.iter())
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(tag("TRACKNUMBER"), Some("2"));
    assert_eq!(tag("TRACKTOTAL"), Some("2"));
    assert_eq!(tag("DISCNUMBER"), None);
}

#[test]
fn a_track_is_tagged_with_its_rounded_tempo_and_its_key() {
    let album = Album {
        sides: vec![side(
            "side-a.wav",
            Track {
                bpm: Some(123.6),
                key: Some("Am".to_string()),
                ..Track::default()
            },
        )],
        ..Album::default()
    };

    let tags = &album.exports()[0].tags;

    assert_eq!(
        tags[tags.len() - 2..],
        [
            ("BPM".to_string(), "124".to_string()),
            ("INITIALKEY".to_string(), "Am".to_string())
        ]
    );
}

#[test]
fn an_album_without_artist_nor_title_is_exported_as_unknown() {
    let album = Album {
        artist: String::new(),
        title: "  ".to_string(),
        sides: vec![side("side-a.wav", Track::default())],
        ..Album::default()
    };

    let export = &album.exports()[0];

    assert_eq!(export.folder, "Unknown Artist/Unknown Album");
}

#[test]
fn an_alac_album_s_tracks_are_exported_as_m4a_files() {
    let album = Album {
        sides: vec![side("side-a.wav", Track::default())],
        format: Format::Alac,
        ..Album::default()
    };

    let export = &album.exports()[0];

    assert_eq!(export.name, "A - Track 1.m4a");
    assert_eq!(export.format, Format::Alac);
}

#[test]
fn a_track_is_tagged_with_its_remixer_else_the_album_s_and_the_album_s_producer_and_copyright() {
    let album = Album {
        remixer: "Silk".to_string(),
        producer: "DJ Sneak".to_string(),
        copyright: "℗ 1997 Strictly Rhythm".to_string(),
        sides: vec![
            side("side-a.wav", Track::default()),
            side(
                "side-b.wav",
                Track {
                    remixer: "Armand Van Helden".to_string(),
                    ..Track::default()
                },
            ),
        ],
        ..Album::default()
    };

    let credits: Vec<Vec<(String, String)>> = (album.exports().iter())
        .map(|e| e.tags[e.tags.len() - 3..].to_vec())
        .collect();

    let tag = |k: &str, v: &str| (k.to_string(), v.to_string());
    assert_eq!(
        credits,
        [
            [
                tag("REMIXER", "Silk"),
                tag("PRODUCER", "DJ Sneak"),
                tag("COPYRIGHT", "℗ 1997 Strictly Rhythm")
            ],
            [
                tag("REMIXER", "Armand Van Helden"),
                tag("PRODUCER", "DJ Sneak"),
                tag("COPYRIGHT", "℗ 1997 Strictly Rhythm")
            ],
        ]
    );
}
