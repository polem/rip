//! The `Encoder` port in pure Rust, for systems without native lossless encoders; or a track streamed into a file.

mod alac;
mod flac;
mod mp4;

use std::io::{Seek, SeekFrom, Write};

use anyhow::{Result, ensure};
use rip_core::Format;
use rip_core::ports::{Encoder, Pcm};

pub struct Rust;

impl Encoder for Rust {
    fn encode(&self, format: Format, rate: u32, frames: &mut dyn Pcm) -> Result<Vec<u8>> {
        match format {
            Format::Flac => flac::encode(rate, frames),
            Format::Alac => alac::encode(rate, frames),
        }
    }
}

/// Makes a file without its audio into its tagged header.
pub type Tag<'a> = &'a dyn Fn(Vec<u8>) -> Result<Vec<u8>>;

/// Encodes the `count` frames into `out` a block at a time after their header, which `tag` makes and which is
/// rewritten in place once the audio is known.
pub fn stream(
    format: Format,
    rate: u32,
    frames: &mut dyn Pcm,
    count: u64,
    tag: Tag,
    out: &mut (impl Write + Seek),
) -> Result<()> {
    let start = out.stream_position()?;
    let mut write = |bytes: &[u8]| Ok(out.write_all(bytes)?);
    let (first, last) = match format {
        Format::Flac => flac::stream(rate, frames, tag, &mut write)?,
        Format::Alac => alac::stream(rate, frames, count, tag, &mut write)?,
    };
    ensure!(first == last.len(), "the header changed size");
    let end = out.stream_position()?;
    out.seek(SeekFrom::Start(start))?;
    out.write_all(&last)?;
    out.seek(SeekFrom::Start(end))?;
    Ok(())
}

/// Takes the bytes of a file being streamed.
type Sink<'a> = &'a mut dyn FnMut(&[u8]) -> Result<()>;
