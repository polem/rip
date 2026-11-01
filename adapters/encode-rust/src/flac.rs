use anyhow::{Result, anyhow};
use flacenc::component::BitRepr;
use flacenc::error::{SourceError, Verify};
use flacenc::source::{Fill, Source};
use rip_core::ports::Pcm;

pub fn encode(rate: u32, frames: &mut dyn Pcm) -> Result<Vec<u8>> {
    let mut config = flacenc::config::Encoder::default();
    // A browser's wasm has no threads to encode on.
    config.multithread = !cfg!(target_family = "wasm");
    let config = config.into_verified().map_err(|(_, e)| anyhow!("{e}"))?;
    let source = Frames { rate, frames };
    let mut stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
        .map_err(|e| anyhow!("{e}"))?;
    // flacenc counts the last, shorter block in the minimum, which the format leaves out: decoders then take
    // the stream for a variable-blocksize one, and Apple's refuse it.
    (stream
        .stream_info_mut()
        .set_block_sizes(config.block_size, config.block_size))
    .map_err(|e| anyhow!("{e}"))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).map_err(|e| anyhow!("{e}"))?;
    Ok(sink.into_inner())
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
