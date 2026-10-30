//! The `Encoder` port in pure Rust, for systems without native lossless encoders.

mod alac;
mod flac;
mod mp4;

use anyhow::Result;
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
