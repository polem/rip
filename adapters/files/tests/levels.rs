use std::fs;

use rip_core::Level;
use rip_core::levels::Meter;
use rip_core::ports::Store;
use store_files::Files;

const RATE: u32 = 8000;

#[test]
fn an_old_format_levels_file_is_detected_and_recomputed_from_the_take_producing_the_same_levels_as_a_fresh_recording_of_that_take()
 {
    let library = tempfile::tempdir().unwrap();
    let files = Files::new(library.path(), library.path());
    // Each sample a whole 24-bit step: the take keeps it exactly.
    let frames: Vec<[f32; 2]> = (0..3 * RATE as i32)
        .map(|i| {
            let sample = ((i * 7919) % 2_000_001 - 1_000_000) as f32 / 8_388_607.0;
            [sample, -sample]
        })
        .collect();
    let mut recorded = Vec::new();
    Meter::new(RATE).push(&frames, &mut recorded);
    let mut take = files.record("1", "side-a.flac", RATE).unwrap();
    take.write(&frames, &recorded).unwrap();
    take.finish().unwrap();
    let folder = library.path().join("1");
    fs::remove_file(folder.join("side-a.levels2")).unwrap();
    fs::write(folder.join("side-a.levels"), [0u8; 8 * 60]).unwrap();

    let levels = files.levels("1", "side-a.flac").unwrap();

    assert_eq!(levels.len(), 60);
    assert_eq!(levels, recorded);
    assert!(!folder.join("side-a.levels").exists());
    assert_eq!(files.levels("1", "side-a.flac").unwrap(), recorded);
}

#[test]
fn new_format_levels_files_are_read_as_is() {
    let library = tempfile::tempdir().unwrap();
    let folder = library.path().join("1");
    fs::create_dir(&folder).unwrap();
    let bytes: Vec<u8> = [0.25f32, 0.5, 0.125, 1.0]
        .iter()
        .flat_map(|f| f.to_le_bytes())
        .collect();
    fs::write(folder.join("side-a.levels2"), bytes).unwrap();

    let levels = Files::new(library.path(), library.path())
        .levels("1", "side-a.flac")
        .unwrap();

    assert_eq!(
        levels,
        [
            Level {
                rms: 0.25,
                peak: 0.5
            },
            Level {
                rms: 0.125,
                peak: 1.0
            }
        ]
    );
}
