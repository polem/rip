use std::sync::{Arc, Mutex};

use anyhow::Result;
use encode_rust::Rust;
use rip_core::ports::{Encoder, Pcm, Store};
use rip_core::sound::Processor;
use rip_core::{Export, Format, Sound};
use store_files::Files;

const RATE: u32 = 48_000;

/// Rust's encoder, keeping the frames it was handed.
struct Keeping(Arc<Mutex<Vec<[i32; 2]>>>);

struct Literal(Vec<[i32; 2]>, usize);

impl Pcm for Literal {
    fn next(&mut self, frames: usize) -> Result<&[[i32; 2]]> {
        let start = self.1;
        self.1 = (start + frames).min(self.0.len());
        Ok(&self.0[start..self.1])
    }
}

impl Encoder for Keeping {
    fn encode(&self, format: Format, rate: u32, frames: &mut dyn Pcm) -> Result<Vec<u8>> {
        let mut kept = self.0.lock().unwrap();
        loop {
            let chunk = frames.next(4096)?;
            if chunk.is_empty() {
                return Rust.encode(format, rate, &mut Literal(kept.clone(), 0));
            }
            kept.extend_from_slice(chunk);
        }
    }
}

#[test]
fn a_track_encoded_from_its_kept_processing_is_the_same_as_one_processed_again_with_its_gain() {
    let library = tempfile::tempdir().unwrap();
    let music = tempfile::tempdir().unwrap();
    let encoded = Arc::new(Mutex::new(Vec::new()));
    let files = Files::with_encoder(
        library.path(),
        music.path(),
        Box::new(Keeping(encoded.clone())),
    );
    let mut seed = 1u32;
    let take: Vec<[f32; 2]> = (0..RATE)
        .map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = 0.01 * (seed as i32 as f32 / i32::MAX as f32);
            let click = if i % 9001 == 0 { 0.6 } else { 0.0 };
            let music = 0.4 * (i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin();
            [music + noise + click, music - noise]
        })
        .collect();
    let mut writer = files.record("1", "side-a.flac", RATE).unwrap();
    writer.write(&take, &[]).unwrap();
    writer.finish().unwrap();
    let export = Export {
        file: "side-a.flac".to_string(),
        start: 1000,
        end: u64::from(RATE) - 1000,
        folder: "Band/Record".to_string(),
        name: "A1 - Song.flac".to_string(),
        tags: Vec::new(),
        cover: None,
        sound: Sound::default(),
        gain: 0.7,
        format: Format::Flac,
    };

    let processed = files.process("1", &export, &mut |_| {}).unwrap();
    processed.export(&export, &mut |_| {}).unwrap();

    let mut processor = Processor::new(RATE, &export.sound).with_gain(export.gain);
    let mut again = Vec::new();
    let frames = export.end - export.start;
    (files.read("1", "side-a.flac", export.start, frames, &mut |f| {
        processor.process(f, &mut again)
    }))
    .unwrap();
    processor.finish(&mut again);
    let quantised: Vec<[i32; 2]> = (again.iter())
        .map(|f| f.map(|x| (x.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32))
        .collect();
    assert_eq!(quantised.len() as u64, frames);
    assert!(*encoded.lock().unwrap() == quantised);
}

#[test]
fn a_processed_track_left_by_a_killed_export_is_removed_when_the_library_is_opened_again() {
    let library = tempfile::tempdir().unwrap();
    std::fs::create_dir(library.path().join("1")).unwrap();
    std::fs::write(library.path().join("1/.processed-abc"), [0; 8]).unwrap();
    std::fs::write(library.path().join("1/album.json"), "{}").unwrap();

    Files::new(library.path(), library.path().join("music"));

    assert!(!library.path().join("1/.processed-abc").exists());
    assert!(library.path().join("1/album.json").exists());
}
