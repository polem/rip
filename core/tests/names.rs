use rip_core::names::{Name, case, clean, credits, queries_from_photos, title};
use rip_core::{Album, Criteria, Field, Reading, ReleaseTrack};

#[test]
fn a_shouted_title_is_title_cased_with_its_small_words_and_apostrophes_in_lower_case() {
    assert_eq!(case("SILK'S ANTHEM OF LIFE"), "Silk's Anthem of Life");
}

#[test]
fn a_shouted_name_keeps_its_acronyms_and_roman_numerals_in_capitals() {
    assert_eq!(
        case("DJ PIERRE & MC SOLAAR VS. THE KLF - PART II"),
        "DJ Pierre & MC Solaar vs. the KLF - Part II"
    );
}

#[test]
fn a_name_not_shouted_keeps_its_case_but_spells_feat_one_way() {
    assert_eq!(case("Kraftwerk Ft. MC Lyte"), "Kraftwerk feat. MC Lyte");
}

#[test]
fn an_artist_printed_before_a_title_is_split_off_and_the_version_kept_after_the_title() {
    let name = title("DJ SNEAK - YOU CAN'T HIDE (VOCAL MIX)");

    assert_eq!(
        name,
        Name {
            artist: "DJ Sneak".to_string(),
            title: "You Can't Hide".to_string(),
            versions: vec!["Vocal Mix".to_string()],
            ..Name::default()
        }
    );
    assert_eq!(name.titled(), "You Can't Hide (Vocal Mix)");
}

#[test]
fn a_version_after_a_dash_goes_in_brackets() {
    assert_eq!(title("Hide - Dub").titled(), "Hide (Dub)");
}

#[test]
fn a_remix_names_its_remixer_but_an_original_mix_none() {
    assert_eq!(
        title("Hide (Armand Van Helden's Remix)").remixer,
        "Armand Van Helden"
    );
    assert_eq!(title("Hide (Silk's Original Mix)").remixer, "");
    assert_eq!(title("Hide (Original Club Remix)").remixer, "");
}

#[test]
fn a_reading_s_guests_move_to_its_artists_and_a_track_s_artist_to_the_track() {
    let reading = Reading {
        artist: "MASTERS AT WORK".to_string(),
        title: "TO BE IN LOVE".to_string(),
        tracks: vec![
            ReleaseTrack {
                position: "A1".to_string(),
                title: "TO BE IN LOVE FEAT. INDIA (ARMAND VAN HELDEN REMIX)".to_string(),
                ..ReleaseTrack::default()
            },
            ReleaseTrack {
                position: "B1".to_string(),
                title: "DJ SNEAK - YOU CAN'T HIDE (VOCAL MIX)".to_string(),
                ..ReleaseTrack::default()
            },
        ],
        ..Reading::default()
    };

    let cleaned = clean(reading);

    assert_eq!(cleaned.artist, "Masters at Work");
    assert_eq!(cleaned.title, "To Be in Love");
    let tracks: Vec<_> = (cleaned.tracks.iter())
        .map(|t| (t.artist.as_str(), t.title.as_str(), t.remixer.as_str()))
        .collect();
    assert_eq!(
        tracks,
        [
            (
                "Masters at Work feat. India",
                "To Be in Love (Armand Van Helden Remix)",
                "Armand Van Helden"
            ),
            ("DJ Sneak", "You Can't Hide (Vocal Mix)", ""),
        ]
    );
}

#[test]
fn credits_are_read_after_their_words_and_the_phonogram_copyright_wins() {
    let lines = [
        "B1 You Can't Hide (Silk Remix) 6:42",
        "Remixed by Silk.",
        "Produced by DJ Sneak & Armand",
        "© 1997 Strictly Rhythm",
        "Made in USA (P) 1997 Strictly Rhythm Records",
    ];

    assert_eq!(
        credits(&lines),
        (
            "Silk".to_string(),
            "DJ Sneak & Armand".to_string(),
            "℗ 1997 Strictly Rhythm Records".to_string()
        )
    );
}

fn album() -> Album {
    Album {
        artist: "DJ SNEAK FEAT. INDIA".to_string(),
        title: "YOU CAN'T HIDE (VOCAL MIX)".to_string(),
        label: "Strictly Rhythm".to_string(),
        ..Album::default()
    }
}

#[test]
fn the_barcode_then_the_catalogue_number_with_then_without_its_label_then_the_names_are_searched() {
    let album = Album {
        barcode: "5012345678900".to_string(),
        catalogue_number: "SR 12345".to_string(),
        ..album()
    };

    assert_eq!(
        queries_from_photos(&album),
        [
            Criteria {
                barcode: Some("5012345678900".to_string()),
                ..Criteria::default()
            },
            Criteria {
                catalogue_number: Some("SR 12345".to_string()),
                label: Some("Strictly Rhythm".to_string()),
                ..Criteria::default()
            },
            Criteria {
                catalogue_number: Some("SR 12345".to_string()),
                ..Criteria::default()
            },
            Criteria {
                artist: Some("DJ Sneak".to_string()),
                title: Some("You Can't Hide".to_string()),
                ..Criteria::default()
            },
        ]
    );
}

#[test]
fn without_codes_the_artist_and_title_are_searched_without_guests_nor_versions() {
    assert_eq!(
        queries_from_photos(&album()),
        [Criteria {
            artist: Some("DJ Sneak".to_string()),
            title: Some("You Can't Hide".to_string()),
            ..Criteria::default()
        }]
    );
}

#[test]
fn the_language_model_s_search_wins_over_the_names_read_but_not_typed() {
    let mut album = Album {
        reading: Reading {
            search_artist: "DJ Sneak".to_string(),
            search_title: "You Can't Hide From Yourself".to_string(),
            ..Reading::default()
        },
        ..album()
    };
    let searched = |album: &Album| queries_from_photos(album)[0].title.clone().unwrap();

    assert_eq!(searched(&album), "You Can't Hide From Yourself");
    album.typed.push(Field::Title);
    assert_eq!(searched(&album), "You Can't Hide");
}
