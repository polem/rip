use rip_core::{Candidate, Source, not_ripped};

fn release(id: &str, format: &str) -> Candidate {
    Candidate {
        source: Source::Discogs,
        id: id.to_string(),
        artist: String::new(),
        title: String::new(),
        year: String::new(),
        label: String::new(),
        catalogue_number: String::new(),
        country: String::new(),
        format: format.to_string(),
        thumbnail: None,
        barcode: String::new(),
        runouts: Vec::new(),
        score: 0,
        reason: String::new(),
    }
}

#[test]
fn the_releases_not_ripped_are_the_vinyl_ones_no_album_is_named_after() {
    let collection = [
        release("1", "Vinyl, 12\""),
        release("2", "Vinyl, LP"),
        release("3", "Vinyl, 12\""),
        release("5", "CD, Album"),
    ];
    let ripped = ["2".to_string(), "4".to_string()];

    assert_eq!(
        not_ripped(&collection, &ripped),
        [release("1", "Vinyl, 12\""), release("3", "Vinyl, 12\"")]
    );
}
