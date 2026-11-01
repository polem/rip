//! Takes kept as WAV, as the native apps record them.

use std::io::{Read, Seek};

use anyhow::Result;
use hound::WavReader;

use crate::FULL_SCALE;

pub(crate) fn is_wav(file: &str) -> bool {
    file.ends_with(".wav")
}

/// The take's rate and frames.
pub(crate) fn spec(take: impl Read) -> Result<(u32, u64)> {
    let wav = WavReader::new(take)?;
    Ok((wav.spec().sample_rate, wav.duration().into()))
}

/// Hands `frames` of `take` from frame `start` to `chunk`, `at_once` at a time: how many there were.
pub(crate) fn read(
    take: impl Read + Seek,
    start: u64,
    frames: u64,
    at_once: usize,
    chunk: &mut dyn FnMut(&[[f32; 2]]) -> Result<()>,
) -> Result<u64> {
    let mut reader = WavReader::new(take)?;
    reader.seek(u32::try_from(start)?)?;
    let mut samples = reader.samples::<i32>().take(2 * usize::try_from(frames)?);
    let mut buffer = Vec::with_capacity(2 * at_once);
    let mut read = 0;
    loop {
        buffer.clear();
        for sample in samples.by_ref().take(2 * at_once) {
            buffer.push(sample? as f32 / FULL_SCALE);
        }
        if buffer.is_empty() {
            return Ok(read);
        }
        let frames = buffer.as_chunks::<2>().0;
        read += frames.len() as u64;
        chunk(frames)?;
    }
}
