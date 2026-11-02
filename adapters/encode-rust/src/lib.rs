//! The `Encoder` port in pure Rust, for systems without native lossless encoders: each track streamed into its file.
//! The native encoders' files are tagged here too.

mod alac;
mod flac;
mod mp4;

use std::io::{self, Read, Seek, SeekFrom, Write};

use anyhow::{Result, ensure};
use rip_core::Format;
use rip_core::ports::{Encoder, Output, Pcm, Tag};

pub struct Rust;

impl Encoder for Rust {
    fn encode(
        &self,
        format: Format,
        rate: u32,
        frames: &mut dyn Pcm,
        count: u64,
        tag: Tag,
        mut out: &mut dyn Output,
    ) -> Result<()> {
        stream(format, rate, frames, count, tag, &mut out)
    }
}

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

/// Copies `file`, encoded untagged as `format`, into `out` with the header `tag` makes: only the header is read
/// into memory, the audio copied.
pub fn tag_file(
    format: Format,
    file: &mut (impl Read + Seek),
    tag: Tag,
    out: &mut dyn Write,
) -> Result<()> {
    let (header, audio) = match format {
        Format::Flac => flac::header(file)?,
        Format::Alac => mp4::header(file)?,
    };
    let length = audio.end - audio.start;
    let mut tagged = tag(header)?;
    if format == Format::Alac {
        mp4::size_mdat(&mut tagged, length)?;
    }
    out.write_all(&tagged)?;
    file.seek(SeekFrom::Start(audio.start))?;
    let copied = io::copy(&mut file.take(length), out)?;
    ensure!(copied == length, "the encoded file was cut short");
    Ok(())
}

/// Takes the bytes of a file being streamed.
type Sink<'a> = &'a mut dyn FnMut(&[u8]) -> Result<()>;
