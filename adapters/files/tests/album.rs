use std::fs;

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
