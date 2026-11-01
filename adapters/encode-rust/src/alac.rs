use alac_encoder::{AlacEncoder, FormatDescription, I24};
use anyhow::{Result, ensure};
use rip_core::ports::Pcm;

use crate::{Sink, Tag, mp4};

pub fn encode(rate: u32, frames: &mut dyn Pcm) -> Result<Vec<u8>> {
    let mut packets = Vec::new();
    let (total, sizes, cookie) = encode_packets(rate, frames, &mut |packet| {
        packets.extend_from_slice(packet);
        Ok(())
    })?;
    mp4::m4a(rate, total, &cookie, &sizes, &packets)
}

/// Writes the header `tag` makes, sized for `count` frames, then each packet as encoded: the header's size, and
/// the header again once the packets' sizes are known.
pub fn stream(
    rate: u32,
    frames: &mut dyn Pcm,
    count: u64,
    tag: Tag,
    write: Sink,
) -> Result<(usize, Vec<u8>)> {
    let packets = count.div_ceil(u64::from(mp4::FRAMES_PER_PACKET));
    let first = tag(mp4::m4a(
        rate,
        count,
        &AlacEncoder::new(&alac(rate)).magic_cookie(),
        &vec![0; usize::try_from(packets)?],
        &[],
    )?)?;
    write(&first)?;
    let mut bytes = 0;
    let (total, sizes, cookie) = encode_packets(rate, frames, &mut |packet| {
        bytes += packet.len();
        write(packet)
    })?;
    ensure!(total == count, "{total} frames encoded of {count}");
    let mut last = tag(mp4::m4a(rate, total, &cookie, &sizes, &[])?)?;
    // The tagged file still ends with its empty `mdat`'s header, which the packets follow.
    let mdat = last.len() - 8;
    ensure!(&last[mdat + 4..] == b"mdat", "the tags moved the audio");
    last[mdat..mdat + 4].copy_from_slice(&u32::try_from(8 + bytes)?.to_be_bytes());
    Ok((first.len(), last))
}

fn alac(rate: u32) -> FormatDescription {
    FormatDescription::alac(f64::from(rate), mp4::FRAMES_PER_PACKET, 2, 24)
}

/// Hands each packet to `write`: the frames, the packets' sizes and the magic cookie.
fn encode_packets(
    rate: u32,
    frames: &mut dyn Pcm,
    write: Sink,
) -> Result<(u64, Vec<u32>, Vec<u8>)> {
    let pcm = FormatDescription::pcm::<I24>(f64::from(rate), 2);
    let alac = alac(rate);
    let mut encoder = AlacEncoder::new(&alac);
    let mut packet = vec![0; alac.max_packet_size()];
    let mut input = Vec::new();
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
        write(&packet[..size])?;
        sizes.push(u32::try_from(size)?);
    }
    // The cookie holds the largest packet's size: only known once every packet is encoded.
    Ok((total, sizes, encoder.magic_cookie()))
}
