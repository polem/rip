use metaflac::block::PictureType;
use rip_core::ports::Store;
use rip_core::{Export, Format, Sound};
use store_files::Files;

#[test]
fn the_album_s_cover_is_embedded_in_each_exported_track_as_its_front_cover() {
    let library = tempfile::tempdir().unwrap();
    let music = tempfile::tempdir().unwrap();
    let files = Files::new(library.path(), music.path());
    let mut take = files.record("1", "side-a.wav", 8000).unwrap();
    take.write(&vec![[0.1, 0.1]; 8000], &[]).unwrap();
    take.finish().unwrap();
    files
        .save_image("1", "cover.jpg", &[0xFF, 0xD8, 0xFF, 0xE0])
        .unwrap();

    files
        .export(
            "1",
            &Export {
                file: "side-a.wav".to_string(),
                start: 0,
                end: 8000,
                folder: "Artist/Record".to_string(),
                name: "A - Song.flac".to_string(),
                tags: Vec::new(),
                cover: Some("cover.jpg".to_string()),
                sound: Sound::default(),
                gain: 1.0,
                format: Format::Flac,
            },
        )
        .unwrap();

    let tag =
        metaflac::Tag::read_from_path(music.path().join("Artist/Record/A - Song.flac")).unwrap();
    let picture = tag.pictures().next().unwrap();
    assert_eq!(picture.picture_type, PictureType::CoverFront);
    assert_eq!(picture.mime_type, "image/jpeg");
    assert_eq!(picture.data, [0xFF, 0xD8, 0xFF, 0xE0]);
}

#[test]
fn the_album_s_cover_is_embedded_in_each_alac_track_as_its_artwork() {
    let library = tempfile::tempdir().unwrap();
    let music = tempfile::tempdir().unwrap();
    let files = Files::new(library.path(), music.path());
    let mut take = files.record("1", "side-a.wav", 8000).unwrap();
    take.write(&vec![[0.1, 0.1]; 8000], &[]).unwrap();
    take.finish().unwrap();
    files
        .save_image("1", "cover.jpg", &[0xFF, 0xD8, 0xFF, 0xE0])
        .unwrap();

    files
        .export(
            "1",
            &Export {
                file: "side-a.wav".to_string(),
                start: 0,
                end: 8000,
                folder: "Artist/Record".to_string(),
                name: "A - Song.m4a".to_string(),
                tags: Vec::new(),
                cover: Some("cover.jpg".to_string()),
                sound: Sound::default(),
                gain: 1.0,
                format: Format::Alac,
            },
        )
        .unwrap();

    let tag =
        mp4ameta::Tag::read_from_path(music.path().join("Artist/Record/A - Song.m4a")).unwrap();
    let artwork = tag.artwork().unwrap();
    assert_eq!(artwork.fmt, mp4ameta::ImgFmt::Jpeg);
    assert_eq!(artwork.data, [0xFF, 0xD8, 0xFF, 0xE0]);
}
