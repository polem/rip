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
pub use memory::Memory;
pub use tags::tag;

const BITS: u16 = 24;
const FULL_SCALE: f32 = ((1 << (BITS - 1)) - 1) as f32;
/// The user's Discogs collection, as last fetched, beside the albums' folders.
const COLLECTION: &str = "collection.json";
/// Frames handed at a time by `read`.
const CHUNK_FRAMES: usize = 4096;

fn quantise(sample: f32) -> i32 {
    (sample.clamp(-1.0, 1.0) * FULL_SCALE).round() as i32
}
