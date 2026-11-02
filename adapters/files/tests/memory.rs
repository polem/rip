use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use rip_core::ports::Store;
use rip_core::{Album, Export, Format, Level, Sound};
use store_files::{Files, Host, Memory, TAKE, TRACKS};

/// A browser's storage, in memory.
#[derive(Clone, Default)]
struct Stored(Arc<Mutex<HashMap<String, Vec<u8>>>>);

impl Stored {
    fn with(path: &str, bytes: Vec<u8>) -> Self {
        Self(Arc::new(Mutex::new(HashMap::from([(
            path.to_string(),
            bytes,
        )]))))
    }
}

impl Host for Stored {
    fn size(&self, path: &str) -> Result<u64> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .get(path)
            .map_or(0, |f| f.len() as u64))
    }

    fn read(&self, path: &str, at: u64, bytes: &mut [u8]) -> Result<usize> {
        let files = self.0.lock().unwrap();
        let rest = &files[path][(at as usize).min(files[path].len())..];
        let read = bytes.len().min(rest.len());
        bytes[..read].copy_from_slice(&rest[..read]);
        Ok(read)
    }

    fn write(&self, path: &str, at: u64, bytes: &[u8]) -> Result<()> {
        let mut files = self.0.lock().unwrap();
        let file = files.entry(path.to_string()).or_default();
        let end = at as usize + bytes.len();
        file.resize(file.len().max(end), 0);
        file[at as usize..end].copy_from_slice(bytes);
        Ok(())
    }
}

#[test]
fn tracks_streamed_one_after_another_through_the_hosts_file_are_those_exported_on_disk() {
    let take: Vec<[f32; 2]> = (0..48_000)
        .map(|i| {
            let music = 0.4 * (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin();
            [music, music * ((i % 7) as f32 / 7.0)]
        })
        .collect();
    let host = Stored::default();
    let memory = Memory::new([], host.clone());
    let library = tempfile::tempdir().unwrap();
    let music = tempfile::tempdir().unwrap();
    let files = Files::new(library.path(), music.path());
    for store in [&memory as &dyn Store, &files] {
        let mut writer = store.record("1", "side-a.flac", 48_000).unwrap();
        writer.write(&take, &[]).unwrap();
        writer.finish().unwrap();
        store
            .save_image("1", "cover.jpg", b"\xFF\xD8 a cover")
            .unwrap();
    }
    for (path, bytes) in memory.changed() {
        host.write(&path, 0, &bytes.unwrap()).unwrap();
    }
    let export = |name: &str, format| Export {
        file: "side-a.flac".to_string(),
        start: 100,
        end: 40_000,
        folder: "Band/Record".to_string(),
        name: name.to_string(),
        tags: vec![("TITLE".to_string(), "Sóng ℗".to_string())],
        cover: Some("cover.jpg".to_string()),
        sound: Sound::default(),
        gain: 0.8,
        format,
    };
    let flac = export("A1 - Sóng.flac", Format::Flac);
    let alac = export("A1 - Sóng.m4a", Format::Alac);

    for (store, export) in [
        (&memory as &dyn Store, &flac),
        (&memory, &alac),
        (&files, &flac),
        (&files, &alac),
    ] {
        store.export("1", export, &mut |_| {}).unwrap();
    }

    let tracks = host.0.lock().unwrap()[TRACKS].clone();
    let streamed: Vec<_> = (memory.exported().into_iter())
        .map(|(path, at, size)| (path, tracks[at as usize..(at + size) as usize].to_vec()))
        .collect();
    let on_disk = |name| std::fs::read(music.path().join("Band/Record").join(name)).unwrap();
    assert_eq!(streamed.len(), 2);
    assert_eq!(streamed[0].0, "Band/Record/A1 - Sóng.flac");
    assert!(streamed[0].1 == on_disk("A1 - Sóng.flac"));
    assert_eq!(streamed[1].0, "Band/Record/A1 - Sóng.m4a");
    assert!(streamed[1].1 == on_disk("A1 - Sóng.m4a"));
    assert_eq!(tracks.len(), streamed[0].1.len() + streamed[1].1.len());
}

#[test]
fn a_take_is_written_to_the_host_s_take_file_reads_back_once_finished_and_is_moved_to_its_place() {
    let host = Stored::default();
    let memory = Memory::new([], host.clone());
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
    assert_eq!(changed, [("1/side-a.levels2".to_string(), true)]);
    assert!(host.0.lock().unwrap()[TAKE].starts_with(b"fLaC"));
    assert_eq!(
        memory.moved(),
        [(TAKE.to_string(), "1/side-a.flac".to_string())]
    );
}

#[test]
fn a_second_take_is_refused_while_the_host_s_take_file_still_holds_the_first() {
    let host = Stored::default();
    let memory = Memory::new([], host.clone());
    let mut first = memory.record("1", "side-a.flac", 44_100).unwrap();
    first.write(&[[0.5, -0.5]; 10_000], &[]).unwrap();
    first.finish().unwrap();
    let written = host.0.lock().unwrap()[TAKE].clone();

    assert!(memory.record("1", "side-b.flac", 44_100).is_err());

    assert!(host.0.lock().unwrap()[TAKE] == written);
    assert_eq!(
        memory.moved(),
        [(TAKE.to_string(), "1/side-a.flac".to_string())]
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
    let memory = Memory::new(
        ["7/album.json".to_string()],
        Stored::with("7/album.json", json),
    );

    assert_eq!(memory.albums().unwrap(), vec![stored]);

    memory.delete("7").unwrap();
    assert!(memory.albums().unwrap().is_empty());
    assert_eq!(memory.changed(), vec![("7/album.json".to_string(), None)]);
}

#[test]
fn a_wav_take_the_host_stored_reads() {
    let mut wav = std::io::Cursor::new(Vec::new());
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 48_000,
        bits_per_sample: 24,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::new(&mut wav, spec).unwrap();
    for i in 0..1000 {
        writer.write_sample(i * 1000).unwrap();
        writer.write_sample(-4_194_304).unwrap();
    }
    writer.finalize().unwrap();
    let bytes = wav.into_inner();
    let memory = Memory::new(
        ["1/side-a.wav".to_string()],
        Stored::with("1/side-a.wav", bytes),
    );

    assert_eq!(memory.take_frames("1", "side-a.wav").unwrap(), 1000);
    let mut read = Vec::new();
    memory
        .read("1", "side-a.wav", 10, 990, &mut |f| {
            read.extend_from_slice(f)
        })
        .unwrap();
    assert_eq!(read.len(), 990);
    assert_eq!(
        read[0],
        [10_000.0 / 8_388_607.0, -4_194_304.0 / 8_388_607.0]
    );
}

/// The files under `folder`, by their path in `root`.
fn files_in(root: &Path, folder: &Path) -> HashMap<String, Vec<u8>> {
    (std::fs::read_dir(folder).unwrap().flatten())
        .flat_map(|entry| match entry.path() {
            path if path.is_dir() => files_in(root, &path),
            path => HashMap::from([(
                path.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                std::fs::read(&path).unwrap(),
            )]),
        })
        .collect()
}

#[test]
fn a_library_written_in_a_browser_is_the_one_the_native_apps_write_and_read() {
    let album = Album {
        id: "1".to_string(),
        title: "Ambient 1".to_string(),
        ..Album::default()
    };
    let frames: Vec<[f32; 2]> = (0..48_000)
        .map(|i| [(i % 100) as f32 / 1000.0, -0.25])
        .collect();
    let level = Level {
        rms: 0.1,
        peak: 0.2,
    };
    let host = Stored::default();
    let memory = Memory::new([], host.clone());
    let native = tempfile::tempdir().unwrap();
    let files = Files::new(native.path(), native.path().join("Music"));
    for store in [&memory as &dyn Store, &files] {
        store.save(&album).unwrap();
        let mut take = store.record("1", "side-a.flac", 48_000).unwrap();
        take.write(&frames, &[level]).unwrap();
        take.finish().unwrap();
        store
            .save_image("1", "cover.jpg", b"\xFF\xD8 a cover")
            .unwrap();
        store.save_log("1", "side-a.flac", &[]).unwrap();
    }

    let browser = tempfile::tempdir().unwrap();
    let moved = (memory.moved().into_iter())
        .map(|(at, path)| (path, Some(host.0.lock().unwrap()[&at].clone().into())));
    for (path, bytes) in memory.changed().into_iter().chain(moved) {
        let path = browser.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes.unwrap()).unwrap();
    }

    assert!(files_in(browser.path(), browser.path()) == files_in(native.path(), native.path()));
    let read = Files::new(browser.path(), browser.path().join("Music"));
    assert_eq!(read.album("1").unwrap(), album);
    assert_eq!(read.take_frames("1", "side-a.flac").unwrap(), 48_000);
}
