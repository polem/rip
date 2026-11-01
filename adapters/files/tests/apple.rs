//! Encoded and tagged tracks read back by Apple's decoder, and FLAC's, when this system has them.

use std::path::Path;
use std::process::Command;

use anyhow::Result;
use encode_rust::Rust;
use hound::WavReader;
use rip_core::Format;
use rip_core::ports::{Encoder, Pcm};

struct Literal {
    frames: Vec<[i32; 2]>,
    at: usize,
}

impl Pcm for Literal {
    fn next(&mut self, frames: usize) -> Result<&[[i32; 2]]> {
        let start = self.at;
        self.at = (start + frames).min(self.frames.len());
        Ok(&self.frames[start..self.at])
    }
}

/// A sine with its right channel apart, a stretch of full-scale noise no predictor compresses, both extremes,
/// then silence: 3 × 4096 + 1000 frames, the last packet partial.
fn signal() -> Vec<[i32; 2]> {
    let sine = (0..4096).map(|i| {
        let l = (7_000_000.0 * (i as f64 * 1000.0 * std::f64::consts::TAU / 96_000.0).sin()) as i32;
        [l, -l / 2 + 3]
    });
    let mut seed = 1u32;
    let noise = (0..4096).map(move |_| {
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed as i32) >> 8
        };
        [next(), next()]
    });
    let extremes = [[8_388_607, -8_388_608], [-8_388_608, 8_388_607]];
    let silence = std::iter::repeat_n([0, 0], 4096 + 1000 - extremes.len());
    sine.chain(noise).chain(extremes).chain(silence).collect()
}

fn installed(tool: &str) -> bool {
    let found = Command::new(tool).arg("-h").output().is_ok();
    if !found {
        eprintln!("skipped: no {tool} on this system");
    }
    found
}

fn run(tool: &str, args: &[&Path]) -> String {
    let output = Command::new(tool).args(args).output().unwrap();
    assert!(output.status.success(), "{tool}: {output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// `file` encoded as `format` at 96 kHz from `signal()`, tagged with a title and a cover.
fn export(format: Format, file: &Path) {
    let mut frames = Literal {
        frames: signal(),
        at: 0,
    };
    let tags = [("TITLE".to_string(), "Song".to_string())];
    let tag =
        |encoded| store_files::tag(format, encoded, &tags, Some(vec![0xFF, 0xD8, 0xFF, 0xE0]));
    let count = frames.frames.len() as u64;
    let mut out = std::fs::File::create(file).unwrap();
    (Rust.encode(format, 96_000, &mut frames, count, &tag, &mut out)).unwrap();
}

fn decoded_by_apple(file: &Path) -> Vec<[i32; 2]> {
    let wav = file.with_extension("wav");
    run(
        "afconvert",
        &[
            Path::new("-f"),
            Path::new("WAVE"),
            Path::new("-d"),
            Path::new("LEI24"),
            file,
            &wav,
        ],
    );
    let samples: Vec<i32> = (WavReader::open(wav).unwrap().samples())
        .map(Result::unwrap)
        .collect();
    samples.as_chunks::<2>().0.to_vec()
}

#[test]
fn alac_decodes_with_apple_s_decoder_to_the_very_24_bit_96_khz_samples_encoded() {
    if !installed("afconvert") {
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("A - Song.m4a");

    export(Format::Alac, &file);

    let info = run("afinfo", &[Path::new("-i"), &file]);
    assert!(info.contains("96000 Hz, alac"), "{info}");
    assert!(info.contains("13288 valid frames"), "{info}");
    assert!(
        info.contains(r#"title                            : "Song""#),
        "{info}"
    );
    assert_eq!(decoded_by_apple(&file), signal());
}

#[test]
fn flac_passes_flac_s_own_test_and_decodes_with_apple_s_decoder_to_the_samples_encoded() {
    if !installed("afconvert") || !installed("flac") {
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("A - Song.flac");

    export(Format::Flac, &file);

    run("flac", &[Path::new("-t"), &file]);
    let info = run("afinfo", &[Path::new("-i"), &file]);
    assert!(
        info.contains(r#"title                            : "Song""#),
        "{info}"
    );
    assert_eq!(decoded_by_apple(&file), signal());
}
