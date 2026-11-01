//! Takes kept as WAV, as the native apps record them.

use std::io::{Read, Seek};

use anyhow::Result;
use hound::WavReader;

use rip_core::ports::Decoding;

use crate::FULL_SCALE;

pub(crate) fn is_wav(file: &str) -> bool {
    file.ends_with(".wav")
}

/// The take's rate and frames.
pub(crate) fn spec(take: impl Read) -> Result<(u32, u64)> {
    let wav = WavReader::new(take)?;
    Ok((wav.spec().sample_rate, wav.duration().into()))
}

/// `frames` of `take` from frame `start`, read `at_once` at a time as they are pulled.
pub(crate) fn frames(
    take: impl Read + Seek + Send + 'static,
    start: u64,
    frames: u64,
    at_once: usize,
) -> Result<Decoding> {
    let mut reader = WavReader::new(take)?;
    reader.seek(u32::try_from(start)?)?;
    let mut samples = (reader.into_samples::<i32>()).take(2 * usize::try_from(frames)?);
    Ok(Box::new(std::iter::from_fn(move || {
        let chunk = (samples.by_ref().take(2 * at_once))
            .map(|sample| Ok(sample? as f32 / FULL_SCALE))
            .collect::<Result<Vec<f32>>>();
        match chunk {
            Ok(chunk) if chunk.is_empty() => None,
            chunk => Some(chunk.map(|c| c.as_chunks::<2>().0.to_vec())),
        }
    })))
}
