use alac_encoder::{AlacEncoder, FormatDescription, I24};
use anyhow::Result;
use rip_core::ports::Pcm;

use crate::mp4;

pub fn encode(rate: u32, frames: &mut dyn Pcm) -> Result<Vec<u8>> {
    let pcm = FormatDescription::pcm::<I24>(f64::from(rate), 2);
    let alac = FormatDescription::alac(f64::from(rate), mp4::FRAMES_PER_PACKET, 2, 24);
    let mut encoder = AlacEncoder::new(&alac);
    let mut packet = vec![0; alac.max_packet_size()];
    let mut input = Vec::new();
    let mut packets = Vec::new();
    let mut sizes = Vec::new();
    let mut total = 0;
    loop {
        let block = frames.next(mp4::FRAMES_PER_PACKET as usize)?;
        if block.is_empty() {
            break;
        }
        total += block.len() as u64;
        input.clear();
        for sample in block.as_flattened() {
            input.extend_from_slice(&sample.to_be_bytes()[1..]);
        }
        let size = encoder.encode(&pcm, &input, &mut packet);
        packets.extend_from_slice(&packet[..size]);
        sizes.push(u32::try_from(size)?);
    }
    // The cookie holds the largest packet's size: only known once every packet is encoded.
    mp4::m4a(rate, total, &encoder.magic_cookie(), &sizes, &packets)
}
