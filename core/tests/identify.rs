use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use rip_core::ports::{
    Capture, Catalog, Fingerprints, Glitches, Input, Opened, Processed, Store, Submission,
    SubmissionStatus, TakeWriter,
};
use rip_core::{
    Album, Candidate, Criteria, Export, Field, Level, Line, Photo, PhotoKind, Reading, Release,
    ReleaseTrack, Ripper, Second, Side, Source, Track,
};
use rtrb::Producer;

struct NoCapture;

impl Capture for NoCapture {
    fn inputs(&self) -> Result<Vec<Input>> {
        unreachable!()
    }

    fn open(
        &self,
        _: Option<&str>,
        _: usize,
        _: Option<u32>,
        _: Producer<[f32; 2]>,
        _: Arc<AtomicBool>,
        _: Arc<Glitches>,
    ) -> Result<Opened> {
        unreachable!()
    }
}

/// Albums in memory; every take plays `frame` throughout.
#[derive(Default)]
struct Memory {
    albums: Mutex<HashMap<String, Album>>,
    levels: HashMap<String, Vec<Level>>,
    frame: [f32; 2],
}

impl Store for Memory {
    fn albums(&self) -> Result<Vec<Album>> {
        Ok(self.albums.lock().unwrap().values().cloned().collect())
    }

    fn album(&self, id: &str) -> Result<Album> {
        Ok(self.albums.lock().unwrap()[id].clone())
    }

    fn save(&self, album: &Album) -> Result<()> {
        (self.albums.lock().unwrap()).insert(album.id.clone(), album.clone());
        Ok(())
    }

    fn delete(&self, _: &str) -> Result<()> {
        unreachable!()
    }

    fn record(&self, _: &str, _: &str, _: u32) -> Result<Box<dyn TakeWriter>> {
        unreachable!()
    }

    fn levels(&self, _: &str, file: &str) -> Result<Vec<Level>> {
        Ok(self.levels[file].clone())
    }

    fn take_frames(&self, _: &str, _: &str) -> Result<u64> {
        unreachable!()
    }

    fn read(
        &self,
        _: &str,
        _: &str,
        _: u64,
        frames: u64,
        chunk: &mut dyn FnMut(&[[f32; 2]]),
    ) -> Result<()> {
        chunk(&vec![self.frame; frames as usize]);
        Ok(())
    }

    fn remove_take(&self, _: &str, _: &str) -> Result<()> {
        unreachable!()
    }

    fn process<'a>(
        &'a self,
        _: &str,
        _: &Export,
        _: &mut dyn FnMut(&[[f32; 2]]),
    ) -> Result<Box<dyn Processed + 'a>> {
        unreachable!()
    }

    fn remove_image(&self, _: &str, _: &str) -> Result<()> {
        Ok(())
    }

    fn save_image(&self, _: &str, _: &str, _: &[u8]) -> Result<()> {
        Ok(())
    }

    fn save_log(&self, _: &str, _: &str, _: &[Second]) -> Result<()> {
        unreachable!()
    }

    fn collection(&self) -> Result<Vec<Candidate>> {
        unreachable!()
    }

    fn save_collection(&self, _: &[Candidate]) -> Result<()> {
        unreachable!()
    }
}

/// A catalogue holding one release; `None` fails.
struct Shelf {
    source: Source,
    candidates: Option<Vec<Candidate>>,
    release: Release,
    image: Option<Vec<u8>>,
}

impl Catalog for Shelf {
    fn source(&self) -> Source {
        self.source
    }

    fn search(&self, _: &Criteria) -> Result<Vec<Candidate>> {
        match &self.candidates {
            Some(candidates) => Ok(candidates.clone()),
            None => bail!("offline"),
        }
    }

    fn release(&self, _: &str) -> Result<Release> {
        Ok(self.release.clone())
    }

    fn image(&self, _: &str) -> Result<Vec<u8>> {
        match &self.image {
            Some(image) => Ok(image.clone()),
            None => bail!("offline"),
        }
    }
}

/// Remembers what it heard: its length and the track's seconds.
#[derive(Default)]
struct Ear(Mutex<Option<(Vec<i16>, u32)>>);

impl Fingerprints for Ear {
    fn releases(&self, mono: &[i16], seconds: u32) -> Result<Vec<Candidate>> {
        *self.0.lock().unwrap() = Some((mono.to_vec(), seconds));
        Ok(Vec::new())
    }

    fn submit(&self, _: &str, _: &[Submission]) -> Result<Vec<u64>> {
        unimplemented!()
    }

    fn submission_status(&self, _: &[u64]) -> Result<Vec<SubmissionStatus>> {
        unimplemented!()
    }
}

fn candidate(id: &str) -> Candidate {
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

fn shelf(candidates: Option<&[&str]>) -> Arc<dyn Catalog> {
    Arc::new(Shelf {
        source: Source::Discogs,
        candidates: candidates.map(|ids| ids.iter().map(|id| candidate(id)).collect()),
        release: Release::default(),
        image: None,
    })
}

fn ripper(
    store: Memory,
    catalogs: Vec<Arc<dyn Catalog>>,
    fingerprints: Option<Arc<dyn Fingerprints>>,
) -> Ripper {
    Ripper::new(Arc::new(NoCapture), Arc::new(store), catalogs, fingerprints).unwrap()
}

/// A side at 20 levels a second, from its stretches of `(seconds, dBFS)`.
fn levels(stretches: &[(usize, f32)]) -> Vec<Level> {
    stretches
        .iter()
        .flat_map(|&(seconds, db)| {
            let rms = 10f32.powf(db / 20.0);
            std::iter::repeat_n(Level { rms, peak: rms }, seconds * 20)
        })
        .collect()
}

fn release_track(position: &str, title: &str) -> ReleaseTrack {
    ReleaseTrack {
        position: position.to_string(),
        title: title.to_string(),
        ..ReleaseTrack::default()
    }
}

/// Album `1` of sides A, B… at 8 kHz from their stretches of `(seconds, dBFS)`, each recorded as one track.
fn recorded(sides: &[&[(usize, f32)]]) -> Memory {
    let mut album = Album {
        id: "1".to_string(),
        ..Album::default()
    };
    let mut takes = HashMap::new();
    for (i, stretches) in sides.iter().enumerate() {
        let file = format!("side-{}.wav", rip_core::album::side_name(i).to_lowercase());
        let frames = stretches.iter().map(|(s, _)| *s as u64 * 8000).sum();
        album.sides.push(Side {
            file: file.clone(),
            rate: 8000,
            frames,
            tracks: vec![Track {
                start: 0,
                end: frames,
                ..Track::default()
            }],
            speed: None,
            music: Vec::new(),
        });
        takes.insert(file, levels(stretches));
    }
    Memory {
        albums: Mutex::new(HashMap::from([("1".to_string(), album)])),
        levels: takes,
        ..Memory::default()
    }
}

fn discogs(release: Release, image: Option<Vec<u8>>) -> Arc<dyn Catalog> {
    Arc::new(Shelf {
        source: Source::Discogs,
        candidates: Some(Vec::new()),
        release,
        image,
    })
}

#[test]
fn a_release_splits_and_names_the_sides_it_was_applied_to() {
    let release = Release {
        artist: "Artist".to_string(),
        title: "Record".to_string(),
        musicbrainz_id: Some("mb-1".to_string()),
        cover: Some("https://img/1.jpg".to_string()),
        tracks: vec![
            release_track("A1", "First"),
            release_track("A2", "Second"),
            release_track("B", "Third"),
        ],
        ..Release::default()
    };
    let store = recorded(&[&[(60, -15.0), (3, -60.0), (50, -15.0)], &[(90, -15.0)]]);
    let ripper = ripper(store, vec![discogs(release, Some(vec![0xFF, 0xD8]))], None);

    let album = ripper.apply_release("1", Source::Discogs, "123").unwrap();

    assert_eq!(album.sides[0].tracks[1].start, 63 * 8000 - 3 * 400);
    let names: Vec<_> = album.exports().into_iter().map(|e| e.name).collect();
    assert_eq!(
        names,
        ["A1 - First.flac", "A2 - Second.flac", "B - Third.flac"]
    );
    assert_eq!(album.discogs_id.as_deref(), Some("123"));
    assert_eq!(album.musicbrainz_id.as_deref(), Some("mb-1"));
    assert_eq!(album.cover.as_deref(), Some("cover.jpg"));
}

/// A MusicBrainz catalogue finding, under `XL 1`, the release of tracks `(position, seconds)`.
fn musicbrainz(tracks: &[(&str, u32)]) -> Arc<dyn Catalog> {
    Arc::new(Shelf {
        source: Source::MusicBrainz,
        candidates: Some(vec![Candidate {
            source: Source::MusicBrainz,
            catalogue_number: "XL 1".to_string(),
            ..candidate("mb-1")
        }]),
        release: Release {
            tracks: (tracks.iter())
                .map(|&(position, seconds)| ReleaseTrack {
                    seconds: Some(seconds),
                    ..release_track(position, "")
                })
                .collect(),
            ..Release::default()
        },
        image: None,
    })
}

fn release_without_lengths() -> Release {
    Release {
        catalogue_number: "XL-1".to_string(),
        tracks: vec![release_track("A1", "First"), release_track("A2", "Second")],
        ..Release::default()
    }
}

#[test]
fn lengths_the_release_lacks_are_borrowed_from_the_same_pressing_elsewhere() {
    let store = recorded(&[&[(60, -15.0), (3, -60.0), (50, -15.0)]]);
    let catalogs = vec![
        discogs(release_without_lengths(), None),
        musicbrainz(&[("A1", 61), ("A2", 52)]),
    ];
    let ripper = ripper(store, catalogs, None);

    let album = ripper.apply_release("1", Source::Discogs, "123").unwrap();

    let lengths: Vec<_> = album.sides[0]
        .tracks
        .iter()
        .map(|t| t.release_seconds)
        .collect();
    assert_eq!(lengths, [Some(61), Some(52)]);
}

#[test]
fn lengths_are_not_borrowed_from_a_pressing_listing_other_tracks_on_a_side() {
    let store = recorded(&[&[(60, -15.0), (3, -60.0), (50, -15.0)]]);
    let catalogs = vec![
        discogs(release_without_lengths(), None),
        musicbrainz(&[("A1", 61), ("B1", 52)]),
    ];
    let ripper = ripper(store, catalogs, None);

    let album = ripper.apply_release("1", Source::Discogs, "123").unwrap();

    let lengths: Vec<_> = album.sides[0]
        .tracks
        .iter()
        .map(|t| t.release_seconds)
        .collect();
    assert_eq!(lengths, [None, None]);
}

#[test]
fn an_auto_split_cuts_an_edited_side_anew_after_its_release_and_names_it() {
    let store = recorded(&[&[(60, -15.0), (3, -60.0), (50, -15.0)]]);
    let ripper = ripper(store, vec![discogs(release_without_lengths(), None)], None);
    ripper.apply_release("1", Source::Discogs, "123").unwrap();
    ripper.merge_with_next("1", 0, 0).unwrap();

    let album = ripper.auto_split("1", 0).unwrap();

    assert_eq!(titles(&album, 0), ["First", "Second"]);
}

#[test]
fn positions_without_side_letters_are_dealt_to_the_sides_as_they_are_split() {
    let release = Release {
        tracks: vec![
            release_track("1", "First"),
            release_track("2", "Second"),
            release_track("3", "Third"),
        ],
        ..Release::default()
    };
    let store = recorded(&[&[(90, -15.0)], &[(40, -15.0), (3, -60.0), (47, -15.0)]]);
    let ripper = ripper(store, vec![discogs(release, None)], None);

    let album = ripper.apply_release("1", Source::Discogs, "123").unwrap();

    let names: Vec<_> = album.exports().into_iter().map(|e| e.name).collect();
    assert_eq!(
        names,
        ["A - First.flac", "B1 - Second.flac", "B2 - Third.flac"]
    );
}

#[test]
fn a_cover_that_fails_to_download_leaves_the_album_named_without_one() {
    let release = Release {
        title: "Record".to_string(),
        cover: Some("https://img/1.jpg".to_string()),
        ..Release::default()
    };
    let ripper = ripper(
        recorded(&[&[(90, -15.0)]]),
        vec![discogs(release, None)],
        None,
    );

    let album = ripper.apply_release("1", Source::Discogs, "123").unwrap();

    assert_eq!(album.title, "Record");
    assert_eq!(album.cover, None);
}

#[test]
fn a_search_interleaves_the_catalogues_answering_and_skips_a_failing_one() {
    let ripper = ripper(
        Memory::default(),
        vec![
            shelf(Some(&["d1", "d2"])),
            shelf(None),
            shelf(Some(&["m1"])),
        ],
        None,
    );

    let found = ripper.search(&[Criteria::default()]).unwrap();

    let ids: Vec<_> = found.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["d1", "m1", "d2"]);
}

#[test]
fn a_search_fails_when_every_catalogue_does() {
    let ripper = ripper(Memory::default(), vec![shelf(None), shelf(None)], None);

    let found = ripper.search(&[Criteria::default()]);

    assert!(found.is_err());
}

#[test]
fn a_track_is_heard_in_mono_at_the_fingerprint_rate() {
    let album = Album {
        id: "1".to_string(),
        sides: vec![Side {
            file: "side-a.wav".to_string(),
            rate: 48_000,
            frames: 240_000,
            tracks: vec![Track {
                start: 48_000,
                end: 192_000,
                ..Track::default()
            }],
            speed: None,
            music: Vec::new(),
        }],
        ..Album::default()
    };
    let store = Memory {
        albums: Mutex::new(HashMap::from([("1".to_string(), album)])),
        frame: [0.6, 0.2],
        ..Memory::default()
    };
    let ear = Arc::new(Ear::default());
    let ripper = ripper(store, Vec::new(), Some(ear.clone()));

    ripper.identify_by_sound("1", 0, 0).unwrap();

    let (mono, seconds) = ear.0.lock().unwrap().take().unwrap();
    assert_eq!((mono.len(), seconds), (33_075, 3));
    assert!((i32::from(mono[16_000]) - 13_107).abs() < 100);
}

fn photo(lines: &[(&str, f32)]) -> Photo {
    Photo {
        lines: (lines.iter())
            .map(|&(text, height)| Line {
                text: text.to_string(),
                height,
            })
            .collect(),
        ..Photo::default()
    }
}

#[test]
fn photos_fill_the_album_and_name_its_tracks_from_the_back_sleeve_s_tracklist() {
    let front = photo(&[("Artist", 0.1), ("Record", 0.08)]);
    let back = photo(&[
        ("A1 First 1:00", 0.02),
        ("A2 Second 0:50", 0.02),
        ("Cat. No. STR 12345", 0.01),
    ]);
    let store = recorded(&[&[(60, -15.0), (3, -60.0), (50, -15.0)]]);
    let ripper = ripper(store, Vec::new(), None);

    let album = ripper.apply_photos("1", vec![front, back]).unwrap();

    assert_eq!(
        (
            album.artist.as_str(),
            album.title.as_str(),
            album.catalogue_number.as_str()
        ),
        ("Artist", "Record", "STR 12345")
    );
    let tracks: Vec<_> = (album.sides[0].tracks.iter())
        .map(|t| (t.title.as_str(), t.release_seconds))
        .collect();
    assert_eq!(tracks, [("First", Some(60)), ("Second", Some(50))]);
}

#[test]
fn a_label_s_tracklist_names_the_tracks_of_the_side_it_names() {
    let label = Photo {
        kind: PhotoKind::Label { side: None },
        ..photo(&[
            ("1. First 0:40", 0.02),
            ("2. Second 0:47", 0.02),
            ("SIDE B", 0.03),
        ])
    };
    let store = recorded(&[&[(90, -15.0)], &[(40, -15.0), (3, -60.0), (47, -15.0)]]);
    let ripper = ripper(store, Vec::new(), None);

    let album = ripper.apply_photos("1", vec![label]).unwrap();

    let names: Vec<_> = album.exports().into_iter().map(|e| e.name).collect();
    assert_eq!(
        names,
        ["A - Track 1.flac", "B1 - First.flac", "B2 - Second.flac"]
    );
}

#[test]
fn a_back_sleeve_without_sides_is_split_across_the_sides_by_its_printed_lengths() {
    let back = Photo {
        kind: PhotoKind::Back,
        ..photo(&[
            ("First 1:00", 0.02),
            ("Second 0:50", 0.02),
            ("Third 1:30", 0.02),
        ])
    };
    let store = recorded(&[&[(60, -15.0), (3, -60.0), (50, -15.0)], &[(90, -15.0)]]);
    let ripper = ripper(store, Vec::new(), None);

    let album = ripper.apply_photos("1", vec![back]).unwrap();

    assert_eq!(titles(&album, 0), ["First", "Second"]);
    assert_eq!(titles(&album, 1), ["Third"]);
}

#[test]
fn a_side_a_label_listing_more_titles_than_side_a_holds_leaves_the_rest_to_side_b() {
    let label = Photo {
        kind: PhotoKind::Label {
            side: Some("A".to_string()),
        },
        ..photo(&[
            ("Artist", 0.06),
            ("First", 0.02),
            ("Second", 0.02),
            ("Third", 0.02),
        ])
    };
    let store = recorded(&[&[(60, -15.0), (3, -60.0), (50, -15.0)], &[(90, -15.0)]]);
    let ripper = ripper(store, Vec::new(), None);
    ripper.resplit("1", 0, None).unwrap();

    let album = ripper.apply_photos("1", vec![label]).unwrap();

    assert_eq!(titles(&album, 0), ["First", "Second"]);
    assert_eq!(titles(&album, 1), ["Third"]);
}

#[test]
fn a_run_out_groove_s_etching_is_kept_as_the_album_s_runout_and_read_for_nothing_else() {
    let runout = Photo {
        kind: PhotoKind::Runout,
        ..photo(&[("STR 12345-A1", 0.02), ("PORKY", 0.02)])
    };
    let ripper = ripper(recorded(&[&[(90, -15.0)]]), Vec::new(), None);

    let album = ripper.apply_photos("1", vec![runout]).unwrap();

    assert_eq!(album.runout, ["STR 12345-A1", "PORKY"]);
    assert_eq!(
        (album.artist.as_str(), album.catalogue_number.as_str()),
        ("", "")
    );
}

#[test]
fn the_sleeve_s_front_is_the_cover_until_a_catalogue_s_replaces_it_for_good() {
    let release = Release {
        cover: Some("https://img/1.jpg".to_string()),
        ..Release::default()
    };
    let front = Photo {
        kind: PhotoKind::Front,
        ..photo(&[("Artist", 0.1)])
    };
    let ripper = ripper(
        recorded(&[&[(90, -15.0)]]),
        vec![discogs(release, Some(vec![0xFF, 0xD8]))],
        None,
    );
    ripper.apply_photos("1", vec![front]).unwrap();

    let from_photo = ripper.photo_cover("1", 0, &[0xFF, 0xD8]).unwrap().cover;
    let from_catalogue = (ripper.apply_release("1", Source::Discogs, "123").unwrap()).cover;
    let after_photo = ripper.photo_cover("1", 0, &[0xFF, 0xD8]).unwrap().cover;

    assert_eq!(from_photo.as_deref(), Some("front-0.jpg"));
    assert_eq!(from_catalogue.as_deref(), Some("cover.jpg"));
    assert_eq!(after_photo.as_deref(), Some("cover.jpg"));
}

#[test]
fn deleting_a_front_photo_drops_its_cover_and_frees_no_file_name_a_photo_left_holds() {
    let front = Photo {
        kind: PhotoKind::Front,
        ..photo(&[("Artist", 0.1)])
    };
    let back = Photo {
        kind: PhotoKind::Back,
        ..photo(&[("Songs", 0.1)])
    };
    let ripper = ripper(recorded(&[&[(90, -15.0)]]), Vec::new(), None);
    ripper.add_photo("1", front, &[0xFF, 0xD8]).unwrap();
    ripper.add_photo("1", back, &[0xFF, 0xD8]).unwrap();
    ripper.photo_cover("1", 0, &[0xFF, 0xD8]).unwrap();

    let deleted = ripper.delete_photo("1", 0).unwrap();
    let added = ripper
        .add_photo("1", Photo::default(), &[0xFF, 0xD8])
        .unwrap();

    assert_eq!(deleted.cover, None);
    assert_eq!(deleted.photos[0].file.as_deref(), Some("photo-2.jpg"));
    assert_eq!(added.photos[1].file.as_deref(), Some("photo-1.jpg"));
}

#[test]
fn a_label_s_crop_is_kept_beside_its_photo_and_its_text_read_instead() {
    let label = Photo {
        kind: PhotoKind::Label { side: None },
        ..photo(&[("CAT. NO", 0.02)])
    };
    let ripper = ripper(recorded(&[&[(90, -15.0)]]), Vec::new(), None);
    ripper.add_photo("1", label, &[0xFF, 0xD8]).unwrap();

    let album = (ripper.photo_crop(
        "1",
        0,
        &[0xFF, 0xD8],
        photo(&[("Cat. No. STR 12345", 0.02)]).lines,
    ))
    .unwrap();

    assert_eq!(album.photos[0].file.as_deref(), Some("photo-1.jpg"));
    assert_eq!(album.photos[0].crop.as_deref(), Some("photo-1-label.jpg"));
    assert_eq!(album.catalogue_number, "STR 12345");
}

#[test]
fn a_photo_no_longer_of_a_label_loses_its_crop() {
    let label = Photo {
        kind: PhotoKind::Label { side: None },
        ..photo(&[("Side A", 0.02)])
    };
    let ripper = ripper(recorded(&[&[(90, -15.0)]]), Vec::new(), None);
    ripper.add_photo("1", label, &[0xFF, 0xD8]).unwrap();
    ripper
        .photo_crop("1", 0, &[0xFF, 0xD8], Vec::new())
        .unwrap();

    let album = ripper.set_photo_kind("1", 0, PhotoKind::Back).unwrap();

    assert_eq!(album.photos[0].crop, None);
}

#[test]
fn a_release_replaces_what_photos_read_and_fills_the_rest_but_keeps_what_the_user_typed() {
    let release = Release {
        title: "Release Title".to_string(),
        label: "Release Label".to_string(),
        year: "1999".to_string(),
        ..Release::default()
    };
    let ripper = ripper(
        recorded(&[&[(90, -15.0)]]),
        vec![discogs(release, None)],
        None,
    );
    let sleeve = photo(&[
        ("Photo Artist", 0.1),
        ("Photo Title", 0.08),
        ("Photo Records", 0.01),
    ]);
    ripper.apply_photos("1", vec![sleeve]).unwrap();
    ripper
        .set_field("1", Field::Title, "Typed Title".to_string())
        .unwrap();

    let album = ripper.apply_release("1", Source::Discogs, "123").unwrap();

    assert_eq!(album.artist, "Photo Artist");
    assert_eq!(album.title, "Typed Title");
    assert_eq!(album.label, "Release Label");
    assert_eq!(album.year, "1999");
}

#[test]
fn undoing_a_release_brings_the_album_back_as_it_was() {
    let release = Release {
        title: "Record".to_string(),
        tracks: vec![release_track("A1", "First"), release_track("A2", "Second")],
        ..Release::default()
    };
    let store = recorded(&[&[(60, -15.0), (3, -60.0), (50, -15.0)]]);
    let ripper = ripper(store, vec![discogs(release, None)], None);
    let before = ripper.albums().unwrap().remove(0);
    ripper.apply_release("1", Source::Discogs, "123").unwrap();

    let album = ripper.undo_release("1").unwrap();

    assert_eq!(album, before);
    assert_eq!(ripper.albums().unwrap(), [before]);
}

#[test]
fn a_search_skips_the_catalogues_switched_off() {
    let musicbrainz = Arc::new(Shelf {
        source: Source::MusicBrainz,
        candidates: Some(vec![candidate("m1")]),
        release: Release::default(),
        image: None,
    });
    let ripper = ripper(
        Memory::default(),
        vec![shelf(Some(&["d1"])), musicbrainz],
        None,
    );
    ripper.set_sources(vec![Source::MusicBrainz]);

    let found = ripper.search(&[Criteria::default()]).unwrap();

    let ids: Vec<_> = found.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["m1"]);
}

/// A catalogue knowing a release by its artist only, as Discogs' does a matrix number read as the catalogue number.
struct ByArtist;

impl Catalog for ByArtist {
    fn source(&self) -> Source {
        Source::Discogs
    }

    fn search(&self, criteria: &Criteria) -> Result<Vec<Candidate>> {
        Ok(match criteria.artist {
            Some(_) => vec![candidate("37112")],
            None => Vec::new(),
        })
    }

    fn release(&self, _: &str) -> Result<Release> {
        unreachable!()
    }

    fn image(&self, _: &str) -> Result<Vec<u8>> {
        unreachable!()
    }
}

#[test]
fn an_album_whose_catalogue_number_finds_nothing_is_searched_by_its_artist_and_title() {
    let album = Album {
        id: "1".to_string(),
        artist: "CeCe Rogers".to_string(),
        title: "Brothers & Sisters".to_string(),
        label: "Atlantic".to_string(),
        catalogue_number: "ST-DM-62979/62983/62980-SP".to_string(),
        ..Album::default()
    };
    let store = Memory {
        albums: Mutex::new(HashMap::from([("1".to_string(), album)])),
        ..Memory::default()
    };
    let ripper = ripper(store, vec![Arc::new(ByArtist)], None);

    let found = ripper.search_album("1").unwrap();

    let ids: Vec<_> = found.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["37112"]);
}

fn read_track(position: &str, title: &str, seconds: Option<u32>) -> ReleaseTrack {
    ReleaseTrack {
        seconds,
        ..release_track(position, title)
    }
}

fn titles(album: &Album, side: usize) -> Vec<&str> {
    (album.sides[side].tracks.iter())
        .map(|t| t.title.as_str())
        .collect()
}

#[test]
fn a_reading_replaces_what_photos_read_and_names_each_side_by_position_but_keeps_what_the_user_typed()
 {
    let store = recorded(&[&[(60, -15.0), (3, -60.0), (50, -15.0)], &[(90, -15.0)]]);
    let ripper = ripper(store, Vec::new(), None);
    let front = photo(&[("Artsit", 0.1), ("Recrod", 0.08)]);
    let back = photo(&[("A1 Frist 1:00", 0.02), ("A2 Secnod 0:50", 0.02)]);
    ripper.apply_photos("1", vec![front, back]).unwrap();
    ripper
        .set_field("1", Field::Title, "Typed Title".to_string())
        .unwrap();
    let reading = Reading {
        artist: "Artist".to_string(),
        title: "Record".to_string(),
        label: "Label".to_string(),
        tracks: vec![
            ReleaseTrack {
                artist: "Guest".to_string(),
                ..read_track("A1", "First", Some(60))
            },
            read_track("A2", "Second", Some(50)),
            read_track("B", "Third", Some(90)),
        ],
        ..Reading::default()
    };

    let album = ripper.apply_reading("1", reading).unwrap();

    assert_eq!(
        (
            album.artist.as_str(),
            album.title.as_str(),
            album.label.as_str()
        ),
        ("Artist", "Typed Title", "Label")
    );
    assert_eq!(titles(&album, 0), ["First", "Second"]);
    assert_eq!(titles(&album, 1), ["Third"]);
    assert_eq!(album.sides[0].tracks[0].artist, "Guest");
    let seconds: Vec<_> = (album.sides.iter().flat_map(|s| &s.tracks))
        .map(|t| t.release_seconds)
        .collect();
    assert_eq!(seconds, [Some(60), Some(50), Some(90)]);
}

#[test]
fn a_new_reading_renames_the_sides_the_last_one_named_but_not_a_side_the_user_retitled() {
    let store = recorded(&[&[(60, -15.0), (3, -60.0), (50, -15.0)], &[(90, -15.0)]]);
    let ripper = ripper(store, Vec::new(), None);
    let first = Reading {
        tracks: vec![
            read_track("A1", "First", None),
            read_track("A2", "Second", None),
            read_track("B", "Tird", None),
        ],
        ..Reading::default()
    };
    ripper.apply_reading("1", first).unwrap();
    ripper
        .set_track_title("1", 0, 1, "Mine".to_string())
        .unwrap();
    let again = Reading {
        tracks: vec![
            read_track("A1", "Uno", None),
            read_track("A2", "Dos", None),
            read_track("B", "Third", None),
        ],
        ..Reading::default()
    };

    let album = ripper.apply_reading("1", again).unwrap();

    assert_eq!(titles(&album, 0), ["First", "Mine"]);
    assert_eq!(titles(&album, 1), ["Third"]);
}

#[test]
fn a_field_a_reading_leaves_empty_stays_the_next_reading_s_to_replace() {
    let ripper = ripper(recorded(&[&[(90, -15.0)]]), Vec::new(), None);
    let artist = |artist: &str| Reading {
        artist: artist.to_string(),
        ..Reading::default()
    };
    ripper.apply_reading("1", artist("Artsit")).unwrap();
    ripper.apply_reading("1", artist("")).unwrap();

    let album = ripper.apply_reading("1", artist("Artist")).unwrap();

    assert_eq!(album.artist, "Artist");
}

#[test]
fn a_reading_s_names_are_cleaned_unless_switched_off_and_its_credits_fill_the_album_and_tracks() {
    let ripper = ripper(recorded(&[&[(90, -15.0)]]), Vec::new(), None);
    let reading = || Reading {
        artist: "DJ SNEAK".to_string(),
        copyright: "℗ 1997 Strictly Rhythm".to_string(),
        tracks: vec![ReleaseTrack {
            remixer: "Silk".to_string(),
            ..read_track("A", "YOU CAN'T HIDE", None)
        }],
        ..Reading::default()
    };

    let cleaned = ripper.apply_reading("1", reading()).unwrap();
    ripper.set_clean_names(false);
    let printed = ripper.apply_reading("1", reading()).unwrap();

    assert_eq!(cleaned.artist, "DJ Sneak");
    assert_eq!(titles(&cleaned, 0), ["You Can't Hide"]);
    assert_eq!(cleaned.copyright, "℗ 1997 Strictly Rhythm");
    assert_eq!(cleaned.sides[0].tracks[0].remixer, "Silk");
    assert_eq!(printed.artist, "DJ SNEAK");
    assert_eq!(titles(&printed, 0), ["YOU CAN'T HIDE"]);
}

/// Knows the release of a track lasting `seconds` only.
struct KnowsTrackOf(u32);

impl Fingerprints for KnowsTrackOf {
    fn releases(&self, _: &[i16], seconds: u32) -> Result<Vec<Candidate>> {
        Ok(match seconds == self.0 {
            true => vec![Candidate {
                country: "UK".to_string(),
                ..candidate("mb-1")
            }],
            false => Vec::new(),
        })
    }

    fn submit(&self, _: &str, _: &[Submission]) -> Result<Vec<u64>> {
        unimplemented!()
    }

    fn submission_status(&self, _: &[u64]) -> Result<Vec<SubmissionStatus>> {
        unimplemented!()
    }
}

#[test]
fn a_fruitless_search_falls_back_to_the_sound_of_each_side_s_first_track_in_turn() {
    let store = recorded(&[&[(3, -20.0)], &[(5, -20.0)]]);
    let ripper = ripper(
        store,
        vec![shelf(Some(&[]))],
        Some(Arc::new(KnowsTrackOf(5))),
    );

    let found = ripper.search_album("1").unwrap();

    let found: Vec<_> = found
        .iter()
        .map(|c| (c.id.as_str(), c.reason.as_str()))
        .collect();
    assert_eq!(found, [("mb-1", "found by sound")]);
}
