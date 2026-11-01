use rip_core::ports::Store;
use rip_core::{Album, Level};
use store_files::Memory;

#[test]
fn a_take_reads_back_once_finished_and_is_handed_to_the_host_with_its_levels() {
    let memory = Memory::new([], |path| panic!("{path} was never stored"));
    let frames: Vec<[f32; 2]> = (0..10_000)
        .map(|i| [(i % 100) as f32 / 1000.0, -0.25])
        .collect();
    let level = Level {
        rms: 0.1,
        peak: 0.2,
    };

    let mut take = memory.record("1", "side-a.flac", 44_100).unwrap();
    take.write(&frames, &[level]).unwrap();
    take.finish().unwrap();

    let mut read = Vec::new();
    memory
        .read("1", "side-a.flac", 0, 10_000, &mut |f| {
            read.extend_from_slice(f)
        })
        .unwrap();
    assert_eq!(read.len(), 10_000);
    let [left, right] = read[42];
    assert!((left - 0.042).abs() < 1e-6 && (right + 0.25).abs() < 1e-6);
    assert_eq!(memory.levels("1", "side-a.flac").unwrap(), vec![level]);
    let changed: Vec<_> = memory
        .changed()
        .into_iter()
        .map(|(path, bytes)| (path, bytes.is_some()))
        .collect();
    assert_eq!(
        changed,
        [
            ("1/side-a.flac".to_string(), true),
            ("1/side-a.levels2".to_string(), true)
        ]
    );
}

#[test]
fn an_album_the_host_stored_is_read_from_it_when_first_asked_and_its_deletion_handed_back() {
    let stored = Album {
        id: "7".to_string(),
        title: "Ambient 1".to_string(),
        ..Album::default()
    };
    let json = serde_json::to_vec(&stored).unwrap();
    let memory = Memory::new(["7/album.json".to_string()], move |_| Ok(json.clone()));

    assert_eq!(memory.albums().unwrap(), vec![stored]);

    memory.delete("7").unwrap();
    assert!(memory.albums().unwrap().is_empty());
    assert_eq!(memory.changed(), vec![("7/album.json".to_string(), None)]);
}
