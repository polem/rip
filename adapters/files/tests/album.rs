use std::fs;

use rip_core::Colour;
use rip_core::ports::Store;
use store_files::Files;

#[test]
fn an_album_saved_with_the_previous_declicker_off_loads_with_the_learned_one_on() {
    let library = tempfile::tempdir().unwrap();
    fs::create_dir(library.path().join("1")).unwrap();
    fs::write(
        library.path().join("1/album.json"),
        r#"{"id": "1", "sound": {"repair_clicks": false, "rumble": true, "normalise": true, "colour": "Neutral", "intensity": 0.5}}"#,
    )
    .unwrap();

    let album = Files::new(library.path(), library.path())
        .album("1")
        .unwrap();

    assert!(album.sound.declick);
    assert!(album.sound.rumble);
}

#[test]
fn an_album_saved_before_declick_sensitivity_loads_with_the_one_it_was_declicked_at() {
    let library = tempfile::tempdir().unwrap();
    fs::create_dir(library.path().join("1")).unwrap();
    fs::write(
        library.path().join("1/album.json"),
        r#"{"id": "1", "sound": {"learned_declick": true, "decrackle_sensitivity": 0.8}}"#,
    )
    .unwrap();

    let album = Files::new(library.path(), library.path())
        .album("1")
        .unwrap();

    assert_eq!(album.sound.declick_sensitivity, 0.5);
}

#[test]
fn an_album_saved_before_mono_bass_loads_with_it_on_and_the_rumble_filter_at_20_hz() {
    let library = tempfile::tempdir().unwrap();
    fs::create_dir(library.path().join("1")).unwrap();
    fs::write(
        library.path().join("1/album.json"),
        r#"{"id": "1", "sound": {"rumble": true, "normalise": true, "colour": "Neutral", "intensity": 0.5}}"#,
    )
    .unwrap();

    let album = Files::new(library.path(), library.path())
        .album("1")
        .unwrap();

    assert_eq!(
        (
            album.sound.rumble_hz,
            album.sound.mono_bass,
            album.sound.mono_bass_hz
        ),
        (20.0, true, 100.0)
    );
    assert_eq!(album.sound.colour, Colour::Neutral);
}
