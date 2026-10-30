use rip_core::pressing::rank;
use rip_core::{Album, Candidate, Line, Photo, Source};

fn pressing(
    id: &str,
    year: &str,
    catalogue_number: &str,
    format: &str,
    runouts: &[&str],
) -> Candidate {
    Candidate {
        source: Source::Discogs,
        id: id.to_string(),
        artist: "The Band".to_string(),
        title: "The Album".to_string(),
        year: year.to_string(),
        label: "XL Recordings".to_string(),
        catalogue_number: catalogue_number.to_string(),
        country: "UK".to_string(),
        format: format.to_string(),
        thumbnail: None,
        barcode: String::new(),
        runouts: runouts.iter().map(|r| r.to_string()).collect(),
        score: 0,
        reason: String::new(),
    }
}

/// An album whose back sleeve prints `back`, one line each, and whose runout reads `runout`.
fn album(back: &[&str], runout: &[&str]) -> Album {
    Album {
        photos: vec![Photo {
            lines: (back.iter())
                .map(|text| Line {
                    text: text.to_string(),
                    height: 0.02,
                })
                .collect(),
            barcodes: Vec::new(),
        }],
        runout: runout.iter().map(|r| r.to_string()).collect(),
        ..Album::default()
    }
}

#[test]
fn the_pressing_whose_catalogue_number_and_runout_match_comes_before_a_reissue_of_the_same_title() {
    let album = album(
        &["XL Recordings", "XLLP 123", "Made in England"],
        &["XLLP 123 A1"],
    );
    let mut candidates = [
        pressing(
            "2",
            "2016",
            "XLLP 123R",
            "Vinyl, LP, Album, Reissue",
            &["XLLP 123R A RE-1"],
        ),
        pressing(
            "1",
            "1994",
            "XLLP 123",
            "Vinyl, LP, Album",
            &["XLLP 123 A1 PORKY", "XLLP 123 B1 PORKY"],
        ),
    ];

    rank(&album, &mut candidates);

    assert_eq!(candidates[0].id, "1");
    assert!(candidates[0].score > candidates[1].score);
}

#[test]
fn a_runout_misread_as_ocr_does_still_matches() {
    let album = album(&[], &["5TR-l2345 AI"]);
    let mut candidates = [pressing("1", "1994", "", "Vinyl", &["STR 12345 A1"])];

    rank(&album, &mut candidates);

    assert_eq!(candidates[0].reason, "runout matches");
}

#[test]
fn the_reason_names_every_detail_shared_with_the_album() {
    let album = album(
        &["XL Recordings", "XLLP 123", "Made in England"],
        &["XLLP 123 A1"],
    );
    let mut candidates = [pressing(
        "1",
        "1994",
        "XLLP 123",
        "Vinyl",
        &["XLLP 123 A1 PORKY"],
    )];

    rank(&album, &mut candidates);

    assert_eq!(
        candidates[0].reason,
        "catalogue number, runout, label and country match"
    );
}
