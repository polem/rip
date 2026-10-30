//! Just enough MP4 for one ALAC track, all its packets in one chunk, `moov` before `mdat`: players start without
//! seeking to the end.

use anyhow::Result;

pub const FRAMES_PER_PACKET: u32 = 4096;

const MATRIX: [u32; 9] = [0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000];

/// `frames` encoded at `rate` into `packets`, of `sizes`, every one `FRAMES_PER_PACKET` long but the last.
pub fn m4a(
    rate: u32,
    frames: u64,
    cookie: &[u8],
    sizes: &[u32],
    packets: &[u8],
) -> Result<Vec<u8>> {
    let duration = u32::try_from(frames)?;
    let ftyp = atom(b"ftyp", b"M4A \0\0\0\0M4A mp42isom");
    let moov = |offset| moov(rate, duration, cookie, sizes, offset);
    let offset = u32::try_from(ftyp.len() + moov(0).len() + 8)?;
    let mut file = [ftyp, moov(offset)].concat();
    file.extend(u32::try_from(8 + packets.len())?.to_be_bytes());
    file.extend(b"mdat");
    file.extend(packets);
    Ok(file)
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
