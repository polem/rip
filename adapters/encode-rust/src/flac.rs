use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;

use anyhow::{Result, anyhow, ensure};
use flacenc::bitsink::ByteSink;
use flacenc::component::{BitRepr, Stream, StreamInfo};
use flacenc::error::{SourceError, Verify};
use flacenc::source::{Context, Fill, FrameBuf, Source};
use rip_core::ports::{Pcm, Tag};

use crate::Sink;

/// Writes the header `tag` makes, then each frame as encoded: the header's size, and the header again once the
/// stream's sizes and checksum are known.
pub fn stream(rate: u32, frames: &mut dyn Pcm, tag: Tag, write: Sink) -> Result<(usize, Vec<u8>)> {
    let mut config = flacenc::config::Encoder::default();
    // flacenc 0.5.1's fixed predictors blow some 24-bit blocks up to hundreds of megabytes: LPC alone codes them
    // as small.
    config.subframe_coding.use_fixed = false;
    let config = config.into_verified().map_err(|(_, e)| anyhow!("{e}"))?;
    let block = config.block_size;
    let header = |info: &StreamInfo| {
        let mut sink = ByteSink::new();
        (Stream::with_stream_info(info.clone()).write(&mut sink)).map_err(|e| anyhow!("{e}"))?;
        tag(sink.into_inner())
    };
    let mut info = StreamInfo::new(rate as usize, 2, 24).map_err(|e| anyhow!("{e}"))?;
    let first = header(&info)?;
    write(&first)?;
    let mut source = Frames { rate, frames };
    let mut buffers = (
        FrameBuf::with_size(2, block).map_err(|e| anyhow!("{e}"))?,
        Context::new(24, 2),
    );
    let mut sink = ByteSink::new();
    while (source.read_samples(block, &mut buffers)).map_err(|e| anyhow!("{e}"))? > 0 {
        let number = buffers.1.current_frame_number().unwrap();
        let frame = flacenc::encode_fixed_size_frame(&config, &buffers.0, number, &info)
            .map_err(|e| anyhow!("{e}"))?;
        info.update_frame_info(&frame);
        sink.clear();
        frame.write(&mut sink).map_err(|e| anyhow!("{e}"))?;
        write(sink.as_slice())?;
    }
    info.set_md5_digest(&buffers.1.md5_digest());
    // flacenc counts the last, shorter block in the minimum, which the format leaves out: decoders then take the
    // stream for a variable-blocksize one, and Apple's refuse it.
    (info.set_block_sizes(block, block)).map_err(|e| anyhow!("{e}"))?;
    Ok((first.len(), header(&info)?))
}

/// The metadata blocks of a FLAC file, and where its frames are.
pub fn header(file: &mut (impl Read + Seek)) -> Result<(Vec<u8>, Range<u64>)> {
    let mut header = vec![0; 4];
    file.read_exact(&mut header)?;
    ensure!(header == b"fLaC", "not a FLAC file");
    loop {
        let at = header.len();
        header.resize(at + 4, 0);
        file.read_exact(&mut header[at..])?;
        let length = u32::from_be_bytes([0, header[at + 1], header[at + 2], header[at + 3]]);
        header.resize(at + 4 + length as usize, 0);
        file.read_exact(&mut header[at + 4..])?;
        if header[at] & 0x80 != 0 {
            let start = header.len() as u64;
            return Ok((header, start..file.seek(SeekFrom::End(0))?));
        }
    }
}

struct Frames<'a> {
    rate: u32,
    frames: &'a mut dyn Pcm,
}

impl Source for Frames<'_> {
    fn channels(&self) -> usize {
        2
    }

    fn bits_per_sample(&self) -> usize {
        24
    }

    fn sample_rate(&self) -> usize {
        self.rate as usize
    }

    fn read_samples<F: Fill>(
        &mut self,
        block_size: usize,
        dest: &mut F,
    ) -> Result<usize, SourceError> {
        let frames = (self.frames.next(block_size))
            .map_err(|e| SourceError::from_io_error(std::io::Error::other(e)))?;
        dest.fill_interleaved(frames.as_flattened())?;
        Ok(frames.len())
    }
}
