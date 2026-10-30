use catalog_musicbrainz::{MusicBrainz, candidates_from_json, query, release_from_json};
use rip_core::ports::Catalog;
use rip_core::{Candidate, Criteria, Release, ReleaseTrack, Source};

#[test]
fn a_release_maps_to_the_domain() {
    let release = release_from_json(include_str!("release-dc919562.json")).unwrap();

    assert_eq!(
        release,
        Release {
            source: Some(Source::MusicBrainz),
            id: "dc919562-19c7-42c8-961c-7ed5520f00bb".into(),
            artist: "Rick Astley".into(),
            title: "Never Gonna Give You Up".into(),
            year: "1987".into(),
            label: "RCA".into(),
            catalogue_number: "PB 41447".into(),
            barcode: "5012394144777".into(),
            runouts: Vec::new(),
            country: "GB".into(),
            discs: 1,
            size: "7\"".into(),
            tracks: vec![
                ReleaseTrack {
                    position: "A".into(),
                    title: "Never Gonna Give You Up".into(),
                    artist: "".into(),
                    seconds: Some(212),
                    musicbrainz_recording: Some("8f3471b5-7e6a-48da-86a9-c1c07a0f47ae".into()),
                    ..ReleaseTrack::default()
                },
                ReleaseTrack {
                    position: "B".into(),
                    title: "Never Gonna Give You Up (instrumental)".into(),
                    artist: "".into(),
                    seconds: Some(210),
                    musicbrainz_recording: Some("a45eb41b-5005-41b8-a0c9-17ba56ee3635".into()),
                    ..ReleaseTrack::default()
                },
            ],
            cover: Some(
                "https://coverartarchive.org/release/dc919562-19c7-42c8-961c-7ed5520f00bb/front"
                    .into()
            ),
            discogs_id: Some("249504".into()),
            musicbrainz_id: None,
        }
    );
}

#[test]
fn a_release_spans_its_media_with_each_tracks_own_artist() {
    let release = release_from_json(
        r#"{"id": "x", "title": "T", "date": "1994", "cover-art-archive": {"front": false},
            "artist-credit": [{"name": "A", "joinphrase": " & "}, {"name": "B", "joinphrase": ""}],
            "media": [
                {"position": 1, "tracks": [{"number": "A1", "title": "One", "length": null,
                    "artist-credit": [{"name": "A", "joinphrase": " & "}, {"name": "B", "joinphrase": ""}],
                    "recording": {"id": "r1"}}]},
                {"position": 2, "tracks": [{"number": "C1", "title": "Two", "length": 61499,
                    "artist-credit": [{"name": "A", "joinphrase": " feat. "}, {"name": "C", "joinphrase": ""}],
                    "recording": {"id": "r2"}}]}
            ]}"#,
    )
    .unwrap();

    assert_eq!(release.discs, 2);
    assert_eq!(release.cover, None);
    assert_eq!(
        release.tracks,
        vec![
            ReleaseTrack {
                position: "A1".into(),
                title: "One".into(),
                artist: "".into(),
                seconds: None,
                musicbrainz_recording: Some("r1".into()),
                ..ReleaseTrack::default()
            },
            ReleaseTrack {
                position: "C1".into(),
                title: "Two".into(),
                artist: "A feat. C".into(),
                seconds: Some(61),
                musicbrainz_recording: Some("r2".into()),
                ..ReleaseTrack::default()
            },
        ]
    );
}

#[test]
fn search_results_put_vinyl_first() {
    let candidates = candidates_from_json(include_str!("search.json")).unwrap();

    assert_eq!(
        candidates[0],
        Candidate {
            source: Source::MusicBrainz,
            id: "dc919562-19c7-42c8-961c-7ed5520f00bb".into(),
            artist: "Rick Astley".into(),
            title: "Never Gonna Give You Up".into(),
            year: "1987".into(),
            label: "RCA".into(),
            catalogue_number: "PB 41447".into(),
            country: "GB".into(),
            format: "7\" Vinyl".into(),
            thumbnail: None,
            barcode: "5012394144777".into(),
            runouts: Vec::new(),
            score: 0,
            reason: String::new(),
        }
    );
    assert_eq!(candidates[1].id, "bd3aadde-cd1b-468d-b3e4-ec7ce00abd5e");
}

#[test]
fn the_query_quotes_every_known_field() {
    let criteria = Criteria {
        catalogue_number: Some("PB 41447".into()),
        year: Some("1987".into()),
        title: Some(r#"Say "Hi""#.into()),
        ..Criteria::default()
    };

    assert_eq!(
        query(&criteria),
        r#"catno:"PB 41447" AND date:"1987" AND release:"Say \"Hi\"""#
    );
}

#[test]
#[ignore = "hits musicbrainz.org"]
fn a_release_is_found_on_musicbrainz() {
    let candidates = MusicBrainz::new()
        .search(&Criteria {
            barcode: Some("5012394144777".into()),
            ..Criteria::default()
        })
        .unwrap();

    assert_eq!(candidates[0].catalogue_number, "PB 41447");
}
