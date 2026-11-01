use mp4ameta::ident::{APPLE_ITUNES_MEAN, FreeformIdentBorrowed};
use rip_core::ports::Store;
use rip_core::{Export, Format, Sound};
use store_files::Files;

fn exported(files: &Files, export: &Export) {
    let processed = files.process("1", export, &mut |_| {}).unwrap();
    processed.export(export, &mut |_| {}).unwrap();
}

#[test]
fn an_alac_track_carries_its_tags_as_itunes_and_picard_atoms() {
    let library = tempfile::tempdir().unwrap();
    let music = tempfile::tempdir().unwrap();
    let files = Files::new(library.path(), music.path());
    let mut take = files.record("1", "side-a.flac", 8000).unwrap();
    take.write(&vec![[0.1, 0.1]; 8000], &[]).unwrap();
    take.finish().unwrap();
    let tags = [
        ("TITLE", "Song"),
        ("ARTIST", "Artist"),
        ("ALBUMARTIST", "Band"),
        ("ALBUM", "Record"),
        ("DATE", "1977"),
        ("TRACKNUMBER", "2"),
        ("TRACKTOTAL", "9"),
        ("DISCNUMBER", "1"),
        ("DISCTOTAL", "2"),
        ("BPM", "124"),
        ("LABEL", "Label"),
        ("RELEASECOUNTRY", "UK"),
        ("MUSICBRAINZ_ALBUMID", "decade"),
        ("MUSICBRAINZ_TRACKID", "c0ffee"),
        ("INITIALKEY", "Am"),
        ("VINYLTRACK", "A2"),
        ("REPLAYGAIN_TRACK_GAIN", "-3.20 dB"),
    ];

    let export = Export {
        file: "side-a.flac".to_string(),
        start: 0,
        end: 8000,
        folder: "Band/Record".to_string(),
        name: "A2 - Song.m4a".to_string(),
        tags: tags.map(|(k, v)| (k.to_string(), v.to_string())).to_vec(),
        cover: None,
        sound: Sound::default(),
        gain: 1.0,
        format: Format::Alac,
    };
    exported(&files, &export);

    let tag =
        mp4ameta::Tag::read_from_path(music.path().join("Band/Record/A2 - Song.m4a")).unwrap();
    let freeform = |name| {
        tag.strings_of(&FreeformIdentBorrowed::new_borrowed(
            APPLE_ITUNES_MEAN,
            name,
        ))
        .collect::<Vec<_>>()
    };
    assert_eq!(tag.title(), Some("Song"));
    assert_eq!(tag.artist(), Some("Artist"));
    assert_eq!(tag.album_artist(), Some("Band"));
    assert_eq!(tag.album(), Some("Record"));
    assert_eq!(tag.year(), Some("1977"));
    assert_eq!(tag.track(), (Some(2), Some(9)));
    assert_eq!(tag.disc(), (Some(1), Some(2)));
    assert_eq!(tag.bpm(), Some(124));
    assert_eq!(freeform("LABEL"), ["Label"]);
    assert_eq!(freeform("MusicBrainz Album Release Country"), ["UK"]);
    assert_eq!(freeform("MusicBrainz Album Id"), ["decade"]);
    assert_eq!(freeform("MusicBrainz Track Id"), ["c0ffee"]);
    assert_eq!(freeform("initialkey"), ["Am"]);
    assert_eq!(freeform("VINYLTRACK"), ["A2"]);
    assert_eq!(freeform("replaygain_track_gain"), ["-3.20 dB"]);
}
