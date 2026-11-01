//! Takes as 24-bit stereo FLAC, written a block at a time as they are recorded and read from any frame.

use std::io::{Read, Seek, SeekFrom, Write};

use anyhow::{Result, anyhow, bail};
use flacenc::bitsink::ByteSink;
use flacenc::component::{BitRepr, StreamInfo};
use flacenc::error::{Verified, Verify};
use flacenc::source::{Fill, FrameBuf};
use symphonia::core::audio::{AudioBufferRef, Signal};
use symphonia::core::codecs::{Decoder, DecoderOptions};
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::default::codecs::FlacDecoder;
use symphonia::default::formats::FlacReader;

use rip_core::ports::Decoding;

use crate::{BITS, FULL_SCALE};

const BLOCK: usize = 4096;
const SEEK_SPACING_SECONDS: u64 = 10;
/// Seek points kept room for in the header: two hours at the spacing, thinned out past that.
const SEEK_POINTS: usize = 720;
/// "fLaC", then each metadata block's 4-byte header before its body.
const HEADER: usize = 4 + 4 + 34 + 4 + 18 * SEEK_POINTS;

pub(crate) struct Writer<W> {
    file: W,
    rate: u32,
    config: Verified<flacenc::config::Encoder>,
    info: StreamInfo,
    block: FrameBuf,
    pending: Vec<i32>,
    sink: ByteSink,
    frames: u64,
    bytes: u64,
    /// The first frame and byte offset past the header of every frame starting a spacing.
    points: Vec<(u64, u64)>,
}

impl<W: Write + Seek> Writer<W> {
    pub(crate) fn create(mut file: W, rate: u32) -> Result<Self> {
        file.write_all(&header(rate, 0, &[]))?;
        let config = flacenc::config::Encoder::default()
            .into_verified()
            .map_err(|(_, e)| anyhow!("{e}"))?;
        Ok(Self {
            file,
            rate,
            config,
            info: StreamInfo::new(rate as usize, 2, BITS.into()).map_err(|e| anyhow!("{e}"))?,
            block: FrameBuf::with_size(2, BLOCK).map_err(|e| anyhow!("{e}"))?,
            pending: Vec::with_capacity(2 * BLOCK),
            sink: ByteSink::new(),
            frames: 0,
            bytes: 0,
            points: Vec::new(),
        })
    }

    pub(crate) fn write(&mut self, samples: impl Iterator<Item = i32>) -> Result<()> {
        for sample in samples {
            self.pending.push(sample);
            if self.pending.len() == 2 * BLOCK {
                self.encode()?;
            }
        }
        Ok(())
    }

    /// Makes every whole block written so far readable: the block being filled waits, a frame cut short
    /// mid-stream would shift every frame number after it.
    pub(crate) fn flush(&mut self) -> Result<()> {
        self.file.seek(SeekFrom::Start(0))?;
        self.file
            .write_all(&header(self.rate, self.frames, &self.points))?;
        self.file.seek(SeekFrom::End(0))?;
        Ok(())
    }

    /// The file, whole.
    pub(crate) fn finish(mut self) -> Result<W> {
        if !self.pending.is_empty() {
            self.encode()?;
        }
        self.flush()?;
        Ok(self.file)
    }

    fn encode(&mut self) -> Result<()> {
        (self.block.fill_interleaved(&self.pending)).map_err(|e| anyhow!("{e}"))?;
        let number = self.frames as usize / BLOCK;
        let frame = flacenc::encode_fixed_size_frame(&self.config, &self.block, number, &self.info)
            .map_err(|e| anyhow!("{e}"))?;
        self.sink.clear();
        frame.write(&mut self.sink).map_err(|e| anyhow!("{e}"))?;
        if self.frames >= self.points.len() as u64 * SEEK_SPACING_SECONDS * u64::from(self.rate) {
            self.points.push((self.frames, self.bytes));
        }
        // Unbuffered, a frame at a time: killed, the file never ends on half a frame.
        self.file.write_all(self.sink.as_slice())?;
        self.frames += (self.pending.len() / 2) as u64;
        self.bytes += self.sink.as_slice().len() as u64;
        self.pending.clear();
        Ok(())
    }
}

/// The stream's metadata, its seek table always the same size so that it is rewritten in place.
fn header(rate: u32, frames: u64, points: &[(u64, u64)]) -> Vec<u8> {
    let mut header = Vec::with_capacity(HEADER);
    header.extend(b"fLaC\0\0\0\x22");
    header.extend([(BLOCK as u16).to_be_bytes(); 2].as_flattened());
    header.extend([0; 6]);
    let packed = u64::from(rate) << 44 | 1 << 41 | u64::from(BITS - 1) << 36 | frames;
    header.extend(packed.to_be_bytes());
    header.extend([0; 16]);
    header.push(0x80 | 3);
    header.extend(&(18 * SEEK_POINTS as u32).to_be_bytes()[1..]);
    let kept = points
        .iter()
        .step_by(points.len().div_ceil(SEEK_POINTS).max(1));
    for &(frame, offset) in kept.clone() {
        header.extend(frame.to_be_bytes());
        header.extend(offset.to_be_bytes());
        header.extend((BLOCK as u16).to_be_bytes());
    }
    for _ in kept.count()..SEEK_POINTS {
        header.extend(u64::MAX.to_be_bytes());
        header.extend([0; 10]);
    }
    header
}

/// The rate and the frames of the take as its header has them: those up to its last flush.
pub(crate) fn spec(take: &mut impl Read) -> Result<(u32, u64)> {
    let mut header = [0; 26];
    take.read_exact(&mut header)?;
    if &header[..4] != b"fLaC" {
        bail!("the take is no FLAC");
    }
    let packed = u64::from_be_bytes(header[18..26].try_into()?);
    Ok(((packed >> 44) as u32, packed & ((1 << 36) - 1)))
}

/// `frames` of `take` from frame `start`, decoded `at_once` at a time as they are pulled.
pub(crate) fn frames(
    mut take: Box<dyn MediaSource>,
    start: u64,
    frames: u64,
    at_once: usize,
) -> Result<Decoding> {
    let mut left = usize::try_from(frames.min(spec(&mut take)?.1.saturating_sub(start)))?;
    if left == 0 {
        return Ok(Box::new(std::iter::empty()));
    }
    take.rewind()?;
    let source = MediaSourceStream::new(take, Default::default());
    let mut reader = FlacReader::try_new(source, &FormatOptions::default())?;
    let track = &reader.tracks()[0];
    let mut decoder = FlacDecoder::try_new(&track.codec_params, &DecoderOptions::default())?;
    let track_id = track.id;
    let mut ts = start;
    // Symphonia's seek sometimes lands a few blocks past the frame asked: asked again before it, it lands before.
    let landed = loop {
        let landed = reader.seek(SeekMode::Accurate, SeekTo::TimeStamp { ts, track_id })?;
        if landed.actual_ts <= start {
            break landed.actual_ts;
        }
        ts = ts.saturating_sub(landed.actual_ts - start + BLOCK as u64);
    };
    let mut skip = usize::try_from(start - landed)?;
    let mut buffer = Vec::with_capacity(at_once);
    let mut next = move || -> Result<Option<Vec<[f32; 2]>>> {
        while buffer.len() < at_once && left > 0 {
            let packet = reader.next_packet()?;
            let AudioBufferRef::S32(decoded) = decoder.decode(&packet)? else {
                bail!("the take is no 24-bit FLAC");
            };
            let from = skip.min(decoded.frames());
            skip -= from;
            let end = decoded.frames().min(from + left);
            let sample = |s: i32| (s >> (32 - BITS)) as f32 / FULL_SCALE;
            buffer.extend(
                (decoded.chan(0)[from..end].iter())
                    .zip(&decoded.chan(1)[from..end])
                    .map(|(l, r)| [sample(*l), sample(*r)]),
            );
            left -= end - from;
        }
        let rest = buffer.split_off(at_once.min(buffer.len()));
        let chunk = std::mem::replace(&mut buffer, rest);
        Ok((!chunk.is_empty()).then_some(chunk))
    };
    Ok(Box::new(std::iter::from_fn(move || next().transpose())))
}
