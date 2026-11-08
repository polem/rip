use std::io::Cursor;

use anyhow::Result;
use rip_core::Format;
use rip_core::ports::Pcm;

const RATE: u32 = 44_100;

struct Literal(Vec<[i32; 2]>, usize);

impl Pcm for Literal {
    fn next(&mut self, frames: usize) -> Result<&[[i32; 2]]> {
        let start = self.1;
        self.1 = (start + frames).min(self.0.len());
        Ok(&self.0[start..self.1])
    }
}

fn sine() -> Vec<[i32; 2]> {
    (0..10_000)
        .map(|i| {
            let x = (i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin();
            [(x * 4_000_000.0) as i32, (x * -2_000_000.0) as i32]
        })
        .collect()
}

/// `frames` encoded untagged by the Rust encoder, then copied through `tag_file` with the title `Song`.
fn tagged(format: Format, frames: &[[i32; 2]]) -> Vec<u8> {
    let mut untagged = Cursor::new(Vec::new());
    let mut pcm = Literal(frames.to_vec(), 0);
    let count = frames.len() as u64;
    encode_rust::stream(format, RATE, &mut pcm, count, &Ok, &mut untagged).unwrap();
    untagged.set_position(0);
    let title = [("TITLE".to_string(), "Song".to_string())];
    let tag = |header| store_files::tag(format, header, &title, None);
    let mut out = Vec::new();
    encode_rust::tag_file(format, &mut untagged, &tag, &mut out).unwrap();
    out
}

fn decoded(file: Vec<u8>, extension: &str) -> Vec<[i32; 2]> {
    let audio = store_files::decode_audio(Box::new(Cursor::new(file)), Some(extension)).unwrap();
    (audio.pcm.flat_map(Result::unwrap))
        .map(|f| f.map(|x| (x * 8_388_608.0).round() as i32))
        .collect()
}

#[test]
fn a_flac_file_is_tagged_with_its_audio_unchanged() {
    let frames = sine();

    let file = tagged(Format::Flac, &frames);

    let tag = metaflac::Tag::read_from(&mut Cursor::new(&file)).unwrap();
    assert_eq!(
        tag.get_vorbis("TITLE").unwrap().collect::<Vec<_>>(),
        ["Song"]
    );
    assert!(decoded(file, "flac") == frames);
}

#[test]
fn an_alac_file_is_tagged_with_its_audio_unchanged() {
    let frames = sine();

    let file = tagged(Format::Alac, &frames);

    let tag = mp4ameta::Tag::read_from(&mut Cursor::new(&file)).unwrap();
    assert_eq!(tag.title(), Some("Song"));
    assert!(decoded(file, "m4a") == frames);
}

#[test]
fn a_file_that_is_not_flac_is_refused_as_flac() {
    let mut wav = Cursor::new(b"RIFF\x24\0\0\0WAVEfmt ".to_vec());

    let tagged = encode_rust::tag_file(Format::Flac, &mut wav, &Ok, &mut Vec::new());

    assert!(tagged.is_err());
}

/// A tone with noise, the signal on which flacenc's fixed predictors made one block of 160 MB.
#[test]
fn a_noisy_tone_encodes_to_flac_smaller_than_its_samples() {
    let mut seed = 1u32;
    let frames: Vec<[i32; 2]> = (0..480_000)
        .map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed >> 9) as f32 / 8_388_608.0 - 0.5;
            let x =
                (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.3 + noise * 0.05;
            let sample = (x * 8_388_607.0) as i32;
            [sample, sample]
        })
        .collect();
    let mut file = Cursor::new(Vec::new());

    encode_rust::stream(
        Format::Flac,
        48_000,
        &mut Literal(frames.clone(), 0),
        frames.len() as u64,
        &Ok,
        &mut file,
    )
    .unwrap();

    assert!(
        file.get_ref().len() < frames.len() * 2 * 3,
        "{} bytes",
        file.get_ref().len()
    );
}
