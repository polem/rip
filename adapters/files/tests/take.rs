use hound::{SampleFormat, WavSpec, WavWriter};
use rip_core::ports::Store;
use store_files::Files;

const RATE: u32 = 8000;

/// `count` frames of noise, each sample a whole 24-bit step: a take keeps them exactly.
fn noise(count: usize) -> Vec<[f32; 2]> {
    let mut seed = 1u32;
    let mut sample = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed as i32 >> 8) as f32 / 8_388_607.0
    };
    (0..count).map(|_| [sample(), sample()]).collect()
}

fn read(files: &Files, file: &str, start: u64, frames: u64) -> Vec<[f32; 2]> {
    let mut read = Vec::new();
    (files.read("1", file, start, frames, &mut |f| read.extend_from_slice(f))).unwrap();
    read
}

#[test]
fn a_take_reads_back_every_sample_it_was_written() {
    let library = tempfile::tempdir().unwrap();
    let files = Files::new(library.path(), library.path());
    let frames = noise(30_001);
    let mut take = files.record("1", "side-a.flac", RATE).unwrap();
    take.write(&frames, &[]).unwrap();
    take.finish().unwrap();

    assert_eq!(files.take_frames("1", "side-a.flac").unwrap(), 30_001);
    assert!(read(&files, "side-a.flac", 0, 30_001) == frames);
}

#[test]
fn a_take_reads_from_any_frame() {
    let library = tempfile::tempdir().unwrap();
    let files = Files::new(library.path(), library.path());
    let frames = noise(25 * RATE as usize);
    let mut take = files.record("1", "side-a.flac", RATE).unwrap();
    take.write(&frames, &[]).unwrap();
    take.finish().unwrap();

    assert!(read(&files, "side-a.flac", 4095, 2) == frames[4095..4097]);
    assert!(read(&files, "side-a.flac", 123_457, 30_000) == frames[123_457..153_457]);
    assert!(read(&files, "side-a.flac", 199_990, 100) == frames[199_990..]);
}

#[test]
fn a_take_reads_from_a_frame_symphonia_s_seek_lands_past() {
    let library = tempfile::tempdir().unwrap();
    let files = Files::new(library.path(), library.path());
    let rate = 96_000;
    let mut seed = 1u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32 - 0.5
    };
    // Groove noise, then chords pulsing over a little noise with a click every 5 s.
    let frames: Vec<[f32; 2]> = (0..12_000_000)
        .map(|i| {
            let t = i as f32 / rate as f32;
            let mut x = 0.001 * noise();
            if i >= 3 * rate {
                let pulse = 0.6 + 0.4 * (std::f32::consts::TAU * 2.0 * t).sin().abs();
                let chord = ([110.0, 220.0, 277.2, 329.6, 440.0].iter())
                    .map(|f| (std::f32::consts::TAU * f * t).sin())
                    .sum::<f32>()
                    / 5.0;
                x += 0.5 * pulse * chord + 0.02 * noise();
                if i % (5 * rate) < 8 {
                    x += 0.3;
                }
            }
            [x, 0.9 * x]
        })
        .collect();
    let mut take = files.record("1", "side-a.flac", rate).unwrap();
    take.write(&frames, &[]).unwrap();
    take.finish().unwrap();

    let quantised = |f: &[f32; 2]| f.map(|x| (x * 8_388_607.0).round() / 8_388_607.0);
    let expected: Vec<_> = frames[6_432_000..6_441_600].iter().map(quantised).collect();
    assert!(read(&files, "side-a.flac", 6_432_000, 9600) == expected);
}

#[test]
fn a_take_whose_recording_was_killed_reads_up_to_its_last_flush() {
    let library = tempfile::tempdir().unwrap();
    let files = Files::new(library.path(), library.path());
    let frames = noise(15_000);
    let mut take = files.record("1", "side-a.flac", RATE).unwrap();
    take.write(&frames[..10_000], &[]).unwrap();
    take.flush().unwrap();
    take.write(&frames[10_000..], &[]).unwrap();
    drop(take);

    // Whole blocks of 4096 frames only.
    assert_eq!(files.take_frames("1", "side-a.flac").unwrap(), 8192);
    assert!(read(&files, "side-a.flac", 0, 15_000) == frames[..8192]);
}

#[test]
fn a_wav_take_recorded_before_flac_still_reads() {
    let library = tempfile::tempdir().unwrap();
    let files = Files::new(library.path(), library.path());
    let frames = noise(1000);
    std::fs::create_dir(library.path().join("1")).unwrap();
    let spec = WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 24,
        sample_format: SampleFormat::Int,
    };
    let mut wav = WavWriter::create(library.path().join("1/side-a.wav"), spec).unwrap();
    for sample in frames.as_flattened() {
        wav.write_sample((sample * 8_388_607.0).round() as i32)
            .unwrap();
    }
    wav.finalize().unwrap();

    assert_eq!(files.take_frames("1", "side-a.wav").unwrap(), 1000);
    assert!(read(&files, "side-a.wav", 10, 990) == frames[10..]);
}
