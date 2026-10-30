use rip_core::photo::{criteria, guess_kind, read, tracklist};
use rip_core::{Criteria, Line, Photo, PhotoKind, Reading, ReleaseTrack};

/// A photo whose lines all have the same height.
fn photo(text: &str) -> Photo {
    sized(&text.lines().map(|l| (l, 0.02)).collect::<Vec<_>>())
}

fn sized(lines: &[(&str, f32)]) -> Photo {
    Photo {
        lines: lines
            .iter()
            .map(|&(text, height)| Line {
                text: text.to_string(),
                height,
            })
            .collect(),
        ..Photo::default()
    }
}

fn lines(text: &str) -> Vec<Line> {
    photo(text).lines
}

fn track(position: &str, title: &str, seconds: Option<u32>) -> ReleaseTrack {
    ReleaseTrack {
        position: position.to_string(),
        title: title.to_string(),
        seconds,
        ..ReleaseTrack::default()
    }
}

#[test]
fn a_back_sleeve_gives_its_catalogue_number_marked_year_label_and_printed_barcode() {
    let back = "Side One\n\
                1. Opening 4:12\n\
                Recorded at Abbey Road, 1993\n\
                LC 0309\n\
                Cat. No.: STR-12345\n\
                ℗ 1994 Strictly Records Ltd.\n\
                5 099749 123458";

    let found = criteria(&[photo(back)]);

    assert_eq!(
        found,
        Criteria {
            barcode: Some("5099749123458".to_string()),
            catalogue_number: Some("STR-12345".to_string()),
            label: Some("Strictly Records".to_string()),
            year: Some("1994".to_string()),
            ..Criteria::default()
        }
    );
}

#[test]
fn the_label_s_code_wins_over_the_sleeve_s_and_a_scanned_barcode_over_the_text() {
    let sleeve = photo("Distributed by PIAS\nMS 9\n0 42284 63262 1");
    let label = Photo {
        barcodes: vec!["5012345678901".to_string(), "5012345678900".to_string()],
        ..photo("SIDE A\n45 RPM\nSTEREO\nXL-123\n2003")
    };

    let found = criteria(&[sleeve, label]);

    assert_eq!(found.catalogue_number.as_deref(), Some("XL-123"));
    assert_eq!(found.barcode.as_deref(), Some("5012345678900"));
    assert_eq!(found.year.as_deref(), Some("2003"));
}

#[test]
fn a_code_with_a_format_in_the_middle_is_read_whole() {
    let back = "Made in England\nZTT 12IS 1\n© 1983 ZTT Records";

    let found = criteria(&[photo(back)]);

    assert_eq!(found.catalogue_number.as_deref(), Some("ZTT 12IS 1"));
    assert_eq!(found.year.as_deref(), Some("1983"));
}

#[test]
fn a_barcode_with_a_wrong_check_digit_is_not_one() {
    let back = "5 012345 678901\nKR 012";

    let found = criteria(&[photo(back)]);

    assert_eq!(found.barcode, None);
    assert_eq!(found.catalogue_number.as_deref(), Some("KR 012"));
}

#[test]
fn speeds_sizes_label_codes_and_side_names_give_nothing() {
    let label = "SIDE 1\nSTEREO\n33 1/3 RPM\n12\" LP\nLC 0309\nMONO 2";

    let found = read(&[photo(label)]);

    assert_eq!(found.artist, "");
    assert_eq!(found.tracks, []);
    assert_eq!(criteria(&[photo(label)]), Criteria::default());
}

#[test]
fn the_two_biggest_names_are_the_artist_and_the_title_in_the_order_printed() {
    let front = sized(&[
        ("Parental Advisory", 0.03),
        ("DAFT PUNK", 0.12),
        ("2001", 0.15),
        ("Discovery", 0.10),
        ("Virgin", 0.04),
    ]);

    let found = read(&[front]);

    assert_eq!(
        (found.artist.as_str(), found.title.as_str()),
        ("DAFT PUNK", "Discovery")
    );
}

#[test]
fn a_sleeve_s_front_and_back_read_as_a_whole_reading() {
    let front = sized(&[("DAFT PUNK", 0.12), ("Discovery", 0.10)]);
    let back = photo(
        "A1 One More Time 5:20\n\
         A2. Aerodynamic\n\
         Cat. No.: STR-12345\n\
         ℗ 2001 Virgin Records Ltd.\n\
         5 099749 123458",
    );

    assert_eq!(
        read(&[front, back]),
        Reading {
            artist: "DAFT PUNK".to_string(),
            title: "Discovery".to_string(),
            year: "2001".to_string(),
            label: "Virgin Records".to_string(),
            catalogue_number: "STR-12345".to_string(),
            barcode: "5099749123458".to_string(),
            tracks: vec![
                track("A1", "One More Time", Some(320)),
                track("A2", "Aerodynamic", None),
            ],
            copyright: "℗ 2001 Virgin Records Ltd.".to_string(),
            ..Reading::default()
        }
    );
}

#[test]
fn tracks_are_read_from_their_positions_with_or_without_lengths() {
    let back = "A1 One More Time 5:20\n\
                A2. Aerodynamic\n\
                B1 - Digital Love (4:58)\n\
                Made in France";

    assert_eq!(
        tracklist(&lines(back)),
        [
            track("A1", "One More Time", Some(320)),
            track("A2", "Aerodynamic", None),
            track("B1", "Digital Love", Some(298)),
        ]
    );
}

#[test]
fn numbered_tracks_under_a_side_s_header_take_its_letter() {
    let back = "Side A\n1. Opening 4:12\n2 Closing\nSide Two\n1) Return 3:05";

    assert_eq!(
        tracklist(&lines(back)),
        [
            track("A1", "Opening", Some(252)),
            track("A2", "Closing", None),
            track("B1", "Return", Some(185)),
        ]
    );
}

#[test]
fn numbers_out_of_sequence_are_no_tracks() {
    let label = "SIDE A\n45 RPM\nXL-123\n2003\n5 099749 123458";

    assert_eq!(tracklist(&lines(label)), []);
}

#[test]
fn each_label_lists_its_own_side_s_tracks() {
    let label = |side: &str, text: &str| Photo {
        kind: PhotoKind::Label {
            side: Some(side.to_string()),
        },
        ..photo(text)
    };

    let found = read(&[
        label("B", "1. Third\n2. Fourth"),
        label("A", "1. First\n2. Second"),
    ]);

    let positions: Vec<_> = found.tracks.iter().map(|t| t.position.as_str()).collect();
    assert_eq!(positions, ["A1", "A2", "B1", "B2"]);
}

#[test]
fn a_label_is_told_by_its_side_and_speed_a_back_sleeve_by_its_barcode() {
    let label = photo("Strictly Records\n1. First\nSide Two\n33 RPM");
    let back = Photo {
        barcodes: vec!["5012345678900".to_string()],
        ..photo("Artist\nRecord")
    };

    assert_eq!(
        guess_kind(&label, false, false),
        PhotoKind::Label {
            side: Some("B".to_string())
        }
    );
    assert_eq!(guess_kind(&back, true, false), PhotoKind::Back);
}

fn label(side: &str, lines: &[(&str, f32)]) -> Photo {
    Photo {
        kind: PhotoKind::Label {
            side: Some(side.to_string()),
        },
        ..sized(lines)
    }
}

fn titled(reading: &Reading) -> Vec<(&str, &str)> {
    (reading.tracks.iter())
        .map(|t| (t.position.as_str(), t.title.as_str()))
        .collect()
}

#[test]
fn a_label_s_unnumbered_title_lines_are_its_side_s_tracks_in_order() {
    let found = read(&[label(
        "B",
        &[
            ("DJ SNEAK", 0.06),
            ("Show Me Love", 0.04),
            ("Fade To Grey", 0.04),
        ],
    )]);

    assert_eq!(
        titled(&found),
        [("B1", "Show Me Love"), ("B2", "Fade To Grey")]
    );
}

#[test]
fn a_label_s_name_code_speed_format_credits_publishing_and_matrix_are_no_titles() {
    let found = read(&[label(
        "A",
        &[
            ("STRICTLY RHYTHM", 0.03),
            ("DJ SNEAK", 0.06),
            ("You Can't Hide", 0.04),
            ("SR 12345", 0.02),
            ("33 RPM", 0.02),
            ("Stereo", 0.02),
            ("Produced by Carlos Sosa", 0.02),
            ("Published by Strictly Songs (BMI)", 0.02),
            ("SR-12345-A1", 0.02),
            ("℗ 1996 Strictly Rhythm Records", 0.02),
        ],
    )]);

    assert_eq!(titled(&found), [("A1", "You Can't Hide")]);
}

#[test]
fn a_version_alone_under_a_title_is_a_track_of_that_title_in_that_version() {
    let found = read(&[label(
        "A",
        &[
            ("DJ SNEAK", 0.06),
            ("You Can't Hide (Vocal Mix)", 0.04),
            ("Dub", 0.04),
            ("Bonus Beats", 0.04),
        ],
    )]);

    assert_eq!(
        titled(&found),
        [
            ("A1", "You Can't Hide (Vocal Mix)"),
            ("A2", "You Can't Hide (Dub)"),
            ("A3", "You Can't Hide (Bonus Beats)"),
        ]
    );
}

#[test]
fn a_side_a_label_listing_side_b_under_its_marker_gives_each_side_its_titles() {
    let found = read(&[label(
        "A",
        &[
            ("DJ SNEAK", 0.06),
            ("Show Me Love", 0.04),
            ("Face B", 0.03),
            ("Fade To Grey", 0.04),
            ("Blue Monday", 0.04),
        ],
    )]);

    assert_eq!(
        titled(&found),
        [
            ("A1", "Show Me Love"),
            ("B1", "Fade To Grey"),
            ("B2", "Blue Monday"),
        ]
    );
}
