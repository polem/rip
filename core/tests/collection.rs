use rip_core::{Candidate, Source, not_ripped};

fn release(id: &str) -> Candidate {
    Candidate {
        source: Source::Discogs,
        id: id.to_string(),
        artist: String::new(),
        title: String::new(),
        year: String::new(),
        label: String::new(),
        catalogue_number: String::new(),
        country: String::new(),
        format: String::new(),
        thumbnail: None,
        barcode: String::new(),
        runouts: Vec::new(),
        score: 0,
        reason: String::new(),
    }
}

#[test]
fn the_releases_not_ripped_are_those_no_album_is_named_after() {
    let collection = [release("1"), release("2"), release("3")];
    let ripped = ["2".to_string(), "4".to_string()];

    assert_eq!(
        not_ripped(&collection, &ripped),
        [release("1"), release("3")]
    );
}
