//! A take's levels beside it: `side-a.levels2` for `side-a.flac`, 8 bytes each, its RMS then its peak.

use std::io::{self, Write};

use rip_core::Level;

pub(crate) fn write(out: &mut impl Write, levels: &[Level]) -> io::Result<()> {
    for level in levels {
        out.write_all(&level.rms.to_le_bytes())?;
        out.write_all(&level.peak.to_le_bytes())?;
    }
    Ok(())
}

pub(crate) fn parse(bytes: &[u8]) -> Vec<Level> {
    let f32_at = |b: &[u8]| f32::from_le_bytes(b.try_into().unwrap());
    bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|b| Level {
            rms: f32_at(&b[..4]),
            peak: f32_at(&b[4..]),
        })
        .collect()
}
