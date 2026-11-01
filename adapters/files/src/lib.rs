//! The `Store` port: on disk, or in memory over a browser's storage; either keeps sides as 24-bit FLAC and exports
//! tracks as tagged FLAC or ALAC.

mod audio;
#[cfg(feature = "disk")]
mod disk;
mod flac;
mod levels;
mod memory;
mod tags;
mod wav;

pub use audio::decode_audio;
#[cfg(feature = "disk")]
pub use audio::open_audio;
#[cfg(feature = "disk")]
pub use disk::Files;
pub use memory::{Host, Memory, TAKE, TRACKS};
pub use tags::tag;

use anyhow::{Result, ensure};
use rip_core::Export;
use rip_core::ports::{Decoding, Pcm};
use rip_core::sound::Processor;

const BITS: u16 = 24;
const FULL_SCALE: f32 = ((1 << (BITS - 1)) - 1) as f32;
/// The user's Discogs collection, as last fetched, beside the albums' folders.
const COLLECTION: &str = "collection.json";
/// Frames handed at a time by `read`.
const CHUNK_FRAMES: usize = 4096;

fn quantise(sample: f32) -> i32 {
    (sample.clamp(-1.0, 1.0) * FULL_SCALE).round() as i32
}

/// Hands each chunk of `frames` to `chunk`: how many frames there were.
fn each(frames: Decoding, chunk: &mut dyn FnMut(&[[f32; 2]]) -> Result<()>) -> Result<u64> {
    let mut read = 0;
    for frames in frames {
        let frames = frames?;
        read += frames.len() as u64;
        chunk(&frames)?;
    }
    Ok(read)
}

/// A track of a take through its chain, times its gain, quantised as the encoder asks for it.
struct Rendered<'a> {
    take: Decoding,
    processor: Processor,
    frames: u64,
    read: u64,
    /// Processed frames, those before `handed` already handed.
    out: Vec<[f32; 2]>,
    handed: usize,
    finished: bool,
    progress: &'a mut dyn FnMut(f32),
    quantised: Vec<[i32; 2]>,
}

impl<'a> Rendered<'a> {
    /// The `frames` of `take` through `export`'s chain.
    fn new(
        take: Decoding,
        rate: u32,
        export: &Export,
        frames: u64,
        progress: &'a mut dyn FnMut(f32),
    ) -> Self {
        Self {
            take,
            processor: Processor::new(rate, &export.sound).with_gain(export.gain),
            frames,
            read: 0,
            out: Vec::new(),
            handed: 0,
            finished: false,
            progress,
            quantised: Vec::new(),
        }
    }
}

impl Pcm for Rendered<'_> {
    fn next(&mut self, frames: usize) -> Result<&[[i32; 2]]> {
        if self.out.len() - self.handed < frames {
            self.out.drain(..self.handed);
            self.handed = 0;
        }
        while self.out.len() - self.handed < frames && !self.finished {
            match self.take.next().transpose()? {
                Some(read) => {
                    self.read += read.len() as u64;
                    self.processor.process(&read, &mut self.out);
                }
                None => {
                    ensure!(self.read == self.frames, "the take ends before the track");
                    self.processor.finish(&mut self.out);
                    self.finished = true;
                }
            }
        }
        let end = self.out.len().min(self.handed + frames);
        self.quantised.clear();
        (self.quantised).extend(self.out[self.handed..end].iter().map(|f| f.map(quantise)));
        self.handed = end;
        (self.progress)(self.read as f32 / self.frames.max(1) as f32);
        Ok(&self.quantised)
    }
}
