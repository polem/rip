use std::f32::consts::TAU;
use std::process::Command;

use fingerprints_acoustid::{AcoustId, fingerprint};
use rip_core::ports::{FINGERPRINT_RATE, Fingerprints, Submission};

/// 40 seconds of chords, two a second, over a little noise: the same samples every run.
fn chords() -> Vec<i16> {
    const CHORDS: [[f32; 3]; 4] = [
        [261.63, 329.63, 392.00],
        [220.00, 261.63, 329.63],
        [174.61, 220.00, 261.63],
        [196.00, 246.94, 293.66],
    ];
    let mut noise = 1u32;
    (0..40 * FINGERPRINT_RATE)
        .map(|i| {
            let t = i as f32 / FINGERPRINT_RATE as f32;
            let chord = CHORDS[(t * 2.0) as usize % CHORDS.len()];
            let tone: f32 = chord.iter().map(|f| (TAU * f * t).sin()).sum::<f32>() / 3.0;
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let hiss = (noise >> 16) as f32 / 65_536.0 - 0.5;
            ((tone * 0.6 + hiss * 0.1) * i16::MAX as f32) as i16
        })
        .collect()
}

#[test]
fn the_fingerprint_is_the_one_fpcalc_prints() {
    let mono = chords();
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("chords.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: FINGERPRINT_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&wav, spec).unwrap();
    mono.iter().for_each(|&s| writer.write_sample(s).unwrap());
    writer.finalize().unwrap();
    let Ok(output) = Command::new("fpcalc").arg("-plain").arg(&wav).output() else {
        eprintln!("skipped: fpcalc not found, install Chromaprint (`brew install chromaprint`)");
        return;
    };

    assert_eq!(
        fingerprint(&mono),
        String::from_utf8(output.stdout).unwrap().trim()
    );
}

#[test]
#[ignore = "calls AcoustID with the key in ACOUSTID_CLIENT"]
fn acoustid_answers_a_lookup() {
    let acoustid = AcoustId::new(std::env::var("ACOUSTID_CLIENT").unwrap());

    acoustid.releases(&chords(), 40).unwrap();
}

#[test]
#[ignore = "submits a synthetic fingerprint to AcoustID's public database for the user in ACOUSTID_USER"]
fn acoustid_takes_a_submission_and_reports_on_it() {
    let acoustid = AcoustId::new(std::env::var("ACOUSTID_CLIENT").unwrap());

    let ids = acoustid
        .submit(
            &std::env::var("ACOUSTID_USER").unwrap(),
            &[Submission {
                mono: chords(),
                seconds: 40,
                musicbrainz_recording: "b1a9c0e9-d987-4042-ae91-78d6a3267d69".to_string(),
            }],
        )
        .unwrap();

    assert_eq!(acoustid.submission_status(&ids).unwrap().len(), 1);
}
