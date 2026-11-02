//! Just enough MP4 for one ALAC track, all its packets in one chunk, `moov` before `mdat`: players start without
//! seeking to the end.

use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;

use anyhow::{Context, Result, bail, ensure};

pub const FRAMES_PER_PACKET: u32 = 4096;

const MATRIX: [u32; 9] = [0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000];

/// The file of `frames` encoded at `rate` into packets of `sizes`, every one `FRAMES_PER_PACKET` long but the last,
/// up to its `mdat`'s header: the packets follow.
pub fn m4a(rate: u32, frames: u64, cookie: &[u8], sizes: &[u32]) -> Result<Vec<u8>> {
    let duration = u32::try_from(frames)?;
    let ftyp = atom(b"ftyp", b"M4A \0\0\0\0M4A mp42isom");
    let moov = |offset| moov(rate, duration, cookie, sizes, offset);
    let offset = u32::try_from(ftyp.len() + moov(0).len() + 8)?;
    let mut file = [ftyp, moov(offset)].concat();
    file.extend(8u32.to_be_bytes());
    file.extend(b"mdat");
    Ok(file)
}

/// Sets the size of the empty `mdat` the tagged `file` ends with, as the `bytes` of audio that follow it.
pub fn size_mdat(file: &mut [u8], bytes: u64) -> Result<()> {
    let mdat = file.len() - 8;
    ensure!(&file[mdat + 4..] == b"mdat", "the tags moved the audio");
    file[mdat..mdat + 4].copy_from_slice(&u32::try_from(8 + bytes)?.to_be_bytes());
    Ok(())
}

/// The `ftyp` and `moov` of an MP4 file followed by an empty `mdat`, `moov` pointing after it, and where the
/// audio is: AudioToolbox writes `moov` after `mdat` once it outgrows the room it keeps for it ahead, which tags
/// would then move.
pub fn header(file: &mut (impl Read + Seek)) -> Result<(Vec<u8>, Range<u64>)> {
    let (mut ftyp, mut moov, mut audio) = (Vec::new(), Vec::new(), None);
    let end = file.seek(SeekFrom::End(0))?;
    let mut at = 0;
    while at < end {
        let mut atom = vec![0; 8];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut atom)?;
        let size = u64::from(u32::from_be_bytes([atom[0], atom[1], atom[2], atom[3]]));
        ensure!(size >= 8, "an MP4 atom of {size} bytes");
        let kept = match &atom[4..] {
            b"mdat" => {
                audio = Some(at + 8..at + size);
                None
            }
            b"ftyp" => Some(&mut ftyp),
            b"moov" => Some(&mut moov),
            _ => None,
        };
        if let Some(kept) = kept {
            Read::by_ref(file).take(size - 8).read_to_end(&mut atom)?;
            *kept = atom;
        }
        at += size;
    }
    let audio = audio.context("no audio in the MP4 file")?;
    let start = (ftyp.len() + moov.len() + 8) as i64;
    rebase(&mut moov, start - audio.start as i64)?;
    Ok((
        [ftyp, moov, vec![0, 0, 0, 8], b"mdat".to_vec()].concat(),
        audio,
    ))
}

/// Moves the chunk offsets of the MP4 `atoms` by `by`.
fn rebase(atoms: &mut [u8], by: i64) -> Result<()> {
    let mut at = 0;
    while at < atoms.len() {
        let size = u32::from_be_bytes(atoms[at..at + 4].try_into()?) as usize;
        ensure!(
            size >= 8 && at + size <= atoms.len(),
            "an MP4 atom of {size} bytes"
        );
        let kind: [u8; 4] = atoms[at + 4..at + 8].try_into()?;
        let content = &mut atoms[at + 8..at + size];
        match &kind {
            b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" => rebase(content, by)?,
            b"stco" => {
                for offset in content[8..].as_chunks_mut::<4>().0 {
                    let moved = i64::from(u32::from_be_bytes(*offset)) + by;
                    *offset = u32::try_from(moved)?.to_be_bytes();
                }
            }
            b"co64" => bail!("64-bit chunk offsets"),
            _ => {}
        }
        at += size;
    }
    Ok(())
}

fn moov(rate: u32, duration: u32, cookie: &[u8], sizes: &[u32], offset: u32) -> Vec<u8> {
    let mvhd = [
        &[0, 0, rate, duration, 0x1_0000, 0x0100_0000, 0, 0][..],
        &MATRIX,
        &[0; 6],
        &[2],
    ]
    .concat();
    let tkhd = [
        &[0, 0, 1, 0, duration, 0, 0, 0, 0x0100_0000][..],
        &MATRIX,
        &[0, 0],
    ]
    .concat();
    let mdhd = [0, 0, rate, duration, 0x55C4_0000];
    let hdlr = [words(&[0, u32::from_be_bytes(*b"soun"), 0, 0, 0]), vec![0]].concat();
    let dref = [words(&[1]), full(b"url ", 1, &[])].concat();
    // The 16.16 field cannot hold rates above 65535: decoders take the rate from the cookie and `mdhd`.
    let entry_rate = if rate <= 0xFFFF { rate << 16 } else { 0 };
    let entry = [
        words(&[0, 1, 0, 0, 0x0002_0018, 0, entry_rate]),
        full(b"alac", 0, cookie),
    ]
    .concat();
    let stsd = [words(&[1]), atom(b"alac", &entry)].concat();
    let stts: Vec<_> = [
        [duration / FRAMES_PER_PACKET, FRAMES_PER_PACKET],
        [1, duration % FRAMES_PER_PACKET],
    ]
    .into_iter()
    .filter(|run| !run.contains(&0))
    .flatten()
    .collect();
    let count = sizes.len() as u32;
    let stbl = [
        full(b"stsd", 0, &stsd),
        full(
            b"stts",
            0,
            &words(&[&[stts.len() as u32 / 2], &stts[..]].concat()),
        ),
        full(b"stsc", 0, &words(&[1, 1, count, 1])),
        full(b"stsz", 0, &words(&[&[0, count][..], sizes].concat())),
        full(b"stco", 0, &words(&[1, offset])),
    ];
    let minf = [
        full(b"smhd", 0, &words(&[0])),
        atom(b"dinf", &full(b"dref", 0, &dref)),
        atom(b"stbl", &stbl.concat()),
    ];
    let mdia = [
        full(b"mdhd", 0, &words(&mdhd)),
        full(b"hdlr", 0, &hdlr),
        atom(b"minf", &minf.concat()),
    ];
    // Flags 7: enabled, in the movie and in its preview.
    let trak = [
        full(b"tkhd", 7, &words(&tkhd)),
        atom(b"mdia", &mdia.concat()),
    ];
    let moov = [
        full(b"mvhd", 0, &words(&mvhd)),
        atom(b"trak", &trak.concat()),
    ];
    atom(b"moov", &moov.concat())
}

fn atom(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    [&(content.len() as u32 + 8).to_be_bytes(), kind, content].concat()
}

/// A full box: version 0 and `flags` first.
fn full(kind: &[u8; 4], flags: u32, content: &[u8]) -> Vec<u8> {
    atom(kind, &[&flags.to_be_bytes(), content].concat())
}

fn words(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_be_bytes()).collect()
}
