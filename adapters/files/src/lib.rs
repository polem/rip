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
pub use memory::{Host, Memory, PROCESSED, TRACKS};
pub use tags::tag;

use std::io::Read;

use anyhow::Result;
use rip_core::ports::Pcm;

const BITS: u16 = 24;
const FULL_SCALE: f32 = ((1 << (BITS - 1)) - 1) as f32;
/// The user's Discogs collection, as last fetched, beside the albums' folders.
const COLLECTION: &str = "collection.json";
/// Frames handed at a time by `read`.
const CHUNK_FRAMES: usize = 4096;

fn quantise(sample: f32) -> i32 {
    (sample.clamp(-1.0, 1.0) * FULL_SCALE).round() as i32
}

/// A kept track's frames, f32, times its gain, read as they are asked for.
struct Gained<'a, R> {
    kept: R,
    gain: f32,
    frames: usize,
    left: usize,
    progress: &'a mut dyn FnMut(f32),
    bytes: Vec<u8>,
    quantised: Vec<[i32; 2]>,
}

impl<'a, R: Read> Gained<'a, R> {
    fn new(kept: R, gain: f32, frames: usize, progress: &'a mut dyn FnMut(f32)) -> Self {
        Self {
            kept,
            gain,
            frames,
            left: frames,
            progress,
            bytes: Vec::new(),
            quantised: Vec::new(),
        }
    }
}

impl<R: Read> Pcm for Gained<'_, R> {
    fn next(&mut self, frames: usize) -> Result<&[[i32; 2]]> {
        let frames = frames.min(self.left);
        self.bytes.resize(8 * frames, 0);
        self.kept.read_exact(&mut self.bytes)?;
        self.left -= frames;
        let gained = |b: &[u8]| quantise(f32::from_le_bytes(b.try_into().unwrap()) * self.gain);
        self.quantised.clear();
        (self.quantised).extend(
            (self.bytes.as_chunks::<8>().0.iter()).map(|f| [gained(&f[..4]), gained(&f[4..])]),
        );
        (self.progress)(1.0 - self.left as f32 / self.frames.max(1) as f32);
        Ok(&self.quantised)
    }
}
