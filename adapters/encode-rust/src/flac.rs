use anyhow::{Result, anyhow};
use flacenc::bitsink::ByteSink;
use flacenc::component::{BitRepr, Stream, StreamInfo};
use flacenc::error::{SourceError, Verify};
use flacenc::source::{Context, Fill, FrameBuf, Source};
use rip_core::ports::{Pcm, Tag};

use crate::Sink;

/// Writes the header `tag` makes, then each frame as encoded: the header's size, and the header again once the
/// stream's sizes and checksum are known.
pub fn stream(rate: u32, frames: &mut dyn Pcm, tag: Tag, write: Sink) -> Result<(usize, Vec<u8>)> {
    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(|(_, e)| anyhow!("{e}"))?;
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
