//! A take's levels beside it: `side-a.levels2` for `side-a.wav`, 8 bytes each, its RMS then its peak.

use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use anyhow::Result;
use hound::WavReader;
use rip_core::Level;
use rip_core::levels::Meter;
use rip_core::ports::Store;

use crate::Files;

pub(crate) fn path(take: &Path) -> PathBuf {
    take.with_extension("levels2")
}

/// Levels of takes recorded before #52, measured over the whole band: their rumble hid the gaps, so they are
/// measured again from the take rather than read.
pub(crate) fn old_path(take: &Path) -> PathBuf {
    take.with_extension("levels")
}

pub(crate) fn write(out: &mut impl Write, levels: &[Level]) -> io::Result<()> {
    for level in levels {
        out.write_all(&level.rms.to_le_bytes())?;
        out.write_all(&level.peak.to_le_bytes())?;
    }
    Ok(())
}

pub(crate) fn read(files: &Files, album: &str, file: &str, take: &Path) -> Result<Vec<Level>> {
    match fs::read(path(take)) {
        Ok(bytes) => Ok(parse(&bytes)),
        Err(e) if e.kind() == ErrorKind::NotFound => measure(files, album, file, take),
        Err(e) => Err(e.into()),
    }
}

fn parse(bytes: &[u8]) -> Vec<Level> {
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

/// Measures the take's levels as its recording would now, read a chunk at a time, and keeps them.
fn measure(files: &Files, album: &str, file: &str, take: &Path) -> Result<Vec<Level>> {
    let _measuring = files.measuring.lock().unwrap();
    if let Ok(bytes) = fs::read(path(take)) {
        return Ok(parse(&bytes));
    }
    let mut meter = Meter::new(WavReader::open(take)?.spec().sample_rate);
    let mut levels = Vec::new();
    let frames = files.take_frames(album, file)?;
    files.read(album, file, 0, frames, &mut |chunk| {
        meter.push(chunk, &mut levels)
    })?;
    let mut bytes = Vec::with_capacity(8 * levels.len());
    write(&mut bytes, &levels)?;
    // Renamed into place: a crash never leaves levels that pass for whole.
    let temporary = take.with_extension("levels2.new");
    fs::write(&temporary, bytes)?;
    fs::rename(temporary, path(take))?;
    match fs::remove_file(old_path(take)) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
        _ => Ok(levels),
    }
}
