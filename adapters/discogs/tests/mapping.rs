use catalog_discogs::{
    Discogs, add_path, candidates_from_json, collection_from_json, release_from_json, search_query,
    token_from_form,
};
use rip_core::ports::{Catalog, Collection};
use rip_core::{Candidate, Criteria, Release, ReleaseTrack, Source};

#[test]
fn the_artist_and_title_are_searched_as_free_text_to_match_the_artist_s_other_names() {
    let criteria = Criteria {
        artist: Some("CeCe Rogers".to_string()),
        title: Some("Brothers & Sisters".to_string()),
        ..Criteria::default()
    };

    assert_eq!(
        search_query(&criteria),
        [
            ("type", "release".to_string()),
            ("q", "CeCe Rogers Brothers & Sisters".to_string()),
        ]
    );
}

#[test]
fn a_release_maps_to_the_domain() {
    let release = release_from_json(include_str!("release-249504.json")).unwrap();

    assert_eq!(
        release,
        Release {
            source: Some(Source::Discogs),
            id: "249504".into(),
            artist: "Rick Astley".into(),
            title: "Never Gonna Give You Up".into(),
            year: "1987".into(),
            label: "RCA".into(),
            catalogue_number: "PB 41447".into(),
            barcode: "5012394144777".into(),
            runouts: vec!["PB 41447 A-1".into()],
            country: "UK".into(),
            discs: 1,
            size: "7\"".into(),
            tracks: vec![
                ReleaseTrack {
                    position: "A".into(),
                    title: "Never Gonna Give You Up".into(),
                    seconds: Some(212),
                    ..ReleaseTrack::default()
                },
                ReleaseTrack {
                    position: "B".into(),
                    title: "Never Gonna Give You Up (Instrumental)".into(),
                    seconds: Some(210),
                    ..ReleaseTrack::default()
                },
            ],
            cover: Some("https://i.discogs.com/-DPFA5hKT8i91jnjn4rLB1zSiuUBFTrGWspu1TpLV30/rs:fit/g:sm/q:90/h:600/w:600/czM6Ly9kaXNjb2dz/LWRhdGFiYXNlLWlt/YWdlcy9SLTI0OTUw/NC0xMzM0NTkyMjEy/LmpwZWc.jpeg".into()),
            ..Release::default()
        }
    );
}

#[test]
fn artists_are_joined_without_their_disambiguation_numbers() {
    let release = release_from_json(
        r#"{"id": 1, "title": "T", "artists": [
            {"name": "Nirvana (2)", "anv": "", "join": "&"},
            {"name": "Sonic Youth", "anv": "", "join": ","},
            {"name": "Blur", "anv": "", "join": ""}
        ]}"#,
    )
    .unwrap();

    assert_eq!(release.artist, "Nirvana & Sonic Youth, Blur");
}

#[test]
fn discs_count_the_vinyls_in_the_set() {
    let release = release_from_json(
        r#"{"id": 1, "title": "T", "formats": [
            {"name": "Vinyl", "qty": "2", "descriptions": ["LP"]},
            {"name": "CD", "qty": "1", "descriptions": ["Album"]},
            {"name": "Vinyl", "qty": "1", "descriptions": ["7\""]}
        ]}"#,
    )
    .unwrap();

    assert_eq!(release.discs, 3);
}

#[test]
fn a_release_without_vinyl_has_one_disc() {
    let release = release_from_json(r#"{"id": 1, "title": "T"}"#).unwrap();

    assert_eq!(release.discs, 1);
}

#[test]
fn only_tracks_are_kept_with_their_own_artists_and_durations() {
    let release = release_from_json(
        r#"{"id": 1, "title": "T",
            "artists": [{"name": "Various", "anv": "", "join": ""}],
            "tracklist": [
                {"position": "", "type_": "heading", "title": "Side A", "duration": ""},
                {"position": "A1", "type_": "track", "title": "One", "duration": "",
                 "artists": [{"name": "Various", "anv": "", "join": ""}]},
                {"position": "A2", "type_": "track", "title": "Two", "duration": "1:02:03",
                 "artists": [{"name": "DJ (12)", "anv": "", "join": "Feat."}, {"name": "MC", "anv": "", "join": ""}]}
            ]}"#,
    )
    .unwrap();

    assert_eq!(
        release.tracks,
        vec![
            ReleaseTrack {
                position: "A1".into(),
                title: "One".into(),
                ..ReleaseTrack::default()
            },
            ReleaseTrack {
                position: "A2".into(),
                title: "Two".into(),
                artist: "DJ Feat. MC".into(),
                seconds: Some(3723),
                ..ReleaseTrack::default()
            },
        ]
    );
}

#[test]
fn search_results_split_artist_from_title_and_put_vinyl_first() {
    let candidates = candidates_from_json(include_str!("search.json")).unwrap();

    assert_eq!(
        candidates[0],
        Candidate {
            source: Source::Discogs,
            id: "249504".into(),
            artist: "Rick Astley".into(),
            title: "Never Gonna Give You Up".into(),
            year: "1987".into(),
            label: "RCA".into(),
            catalogue_number: "PB 41447".into(),
            country: "UK".into(),
            format: "Vinyl, 7\", 45 RPM, Single, Stereo".into(),
            thumbnail: Some("https://i.discogs.com/R-249504-thumb.jpeg".into()),
            barcode: String::new(),
            runouts: Vec::new(),
            score: 0,
            reason: String::new(),
        }
    );
    assert_eq!(candidates[1].id, "1424543");
    assert_eq!(candidates[1].thumbnail, None);
}

#[test]
fn an_oauth_response_gives_its_token_and_secret() {
    let token = token_from_form(
        "oauth_token=TfNrRqgkiw&oauth_token_secret=JLzKBlrfZf&oauth_callback_confirmed=true",
    )
    .unwrap();

    assert_eq!(token, ("TfNrRqgkiw".into(), "JLzKBlrfZf".into()));
}

#[test]
#[ignore = "hits api.discogs.com"]
fn a_release_is_fetched_from_discogs() {
    let release = Discogs::anonymous().release("249504").unwrap();

    assert_eq!(release.catalogue_number, "PB 41447");
}

#[test]
fn a_collection_page_maps_its_releases_and_tells_how_many_pages_follow() {
    let (releases, pages) = collection_from_json(include_str!("collection-page.json")).unwrap();

    assert_eq!(pages, 2032);
    assert_eq!(
        releases[1],
        Candidate {
            source: Source::Discogs,
            id: "4029".into(),
            artist: "Herbert".into(),
            title: "Bodily Functions".into(),
            year: "2001".into(),
            label: "!K7 Records".into(),
            catalogue_number: "!K7097CD".into(),
            country: String::new(),
            format: "CD, Album".into(),
            thumbnail: Some("https://i.discogs.com/5GQh0p-xfGpnzXJT56rDb8CHp4hz1LogPDAxWZXWAaA/rs:fit/g:sm/q:40/h:150/w:150/czM6Ly9kaXNjb2dz/LWRhdGFiYXNlLWlt/YWdlcy9SLTQwMjkt/MTI1NzE4OTI0NC5q/cGVn.jpeg".into()),
            barcode: String::new(),
            runouts: Vec::new(),
            score: 0,
            reason: String::new(),
        }
    );
    assert_eq!(releases[0].format, "Vinyl, 12\", 45 RPM, EP");
}

#[test]
fn a_release_is_added_to_the_user_s_uncategorized_folder() {
    assert_eq!(
        add_path("dj shadow", "249504"),
        "/users/dj%20shadow/collection/folders/1/releases/249504"
    );
}

#[test]
fn the_collection_needs_the_user_connected() {
    let error = Discogs::with_consumer("key", "secret")
        .releases()
        .unwrap_err();

    assert_eq!(error.to_string(), "not connected to Discogs");
}
