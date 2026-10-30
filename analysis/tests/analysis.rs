use std::f64::consts::TAU;

use rip_analysis::{Analyser, Analysis, Key};

const RATE: u32 = 44_100;

/// A kick on every beat and a hi-hat between them, as in house music.
fn four_on_the_floor(bpm: f64, seconds: f64) -> Vec<[f32; 2]> {
    let beat = 60.0 / bpm;
    let mut noise: u32 = 1;
    (0..(seconds * f64::from(RATE)) as usize)
        .map(|s| {
            let t = s as f64 / f64::from(RATE);
            let since_kick = t % beat;
            let since_hat = (t + beat / 2.0) % beat;
            noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let hiss = f64::from(noise >> 16) / 32_768.0 - 1.0;
            let kick = 0.8 * (TAU * 55.0 * since_kick).sin() * (-since_kick / 0.08).exp();
            let hat = 0.15 * hiss * (-since_hat / 0.01).exp();
            let v = (kick + hat) as f32;
            [v, v]
        })
        .collect()
}

/// `chords` of semitones above A 220 Hz × `shift`, two seconds each, over a drone of that A.
fn song(chords: &[[i32; 3]], shift: f64, seconds: f64) -> Vec<[f32; 2]> {
    let note = |semitones: i32, t: f64| {
        (TAU * 220.0 * shift * 2f64.powf(f64::from(semitones) / 12.0) * t).sin()
    };
    (0..(seconds * f64::from(RATE)) as usize)
        .map(|s| {
            let t = s as f64 / f64::from(RATE);
            let chord = chords[(t / 2.0) as usize % chords.len()];
            let v =
                (0.3 * note(0, t) + chord.iter().map(|&n| 0.12 * note(n, t)).sum::<f64>()) as f32;
            [v, v]
        })
        .collect()
}

/// I–vi–IV–V.
const A_MAJOR: [[i32; 3]; 4] = [[0, 4, 7], [9, 12, 16], [5, 9, 12], [7, 11, 14]];
/// i–iv–V–i, the V's G# tying it to A minor rather than C major.
const A_MINOR: [[i32; 3]; 4] = [[0, 3, 7], [5, 8, 12], [7, 11, 14], [0, 3, 7]];

fn analyse(frames: &[[f32; 2]]) -> Analysis {
    let mut analyser = Analyser::new(RATE);
    for chunk in frames.chunks(4096) {
        analyser.push(chunk);
    }
    analyser.finish()
}

#[test]
fn finds_the_tempo_of_a_124_bpm_kick_pattern() {
    let bpm = analyse(&four_on_the_floor(124.0, 60.0)).grid.unwrap().bpm;

    assert!((bpm - 124.0).abs() <= 0.05, "{bpm}");
}

#[test]
fn the_first_bar_of_a_124_bpm_kick_pattern_starts_on_its_first_kick() {
    let mut frames = vec![[0.0; 2]; (0.7 * f64::from(RATE)) as usize];
    frames.extend(four_on_the_floor(124.0, 30.0));

    let grid = analyse(&frames).grid.unwrap();

    assert!((grid.downbeat_seconds - 0.7).abs() <= 0.01, "{grid:?}");
}

#[test]
fn finds_a_slower_tempo_without_doubling_it() {
    let bpm = analyse(&four_on_the_floor(100.0, 60.0)).grid.unwrap().bpm;

    assert!((bpm - 100.0).abs() <= 0.05, "{bpm}");
}

#[test]
fn silence_has_no_tempo_key_nor_tuning() {
    let analysis = analyse(&vec![[0.0; 2]; 30 * RATE as usize]);

    assert_eq!(
        analysis,
        Analysis {
            grid: None,
            key: None,
            tuning_cents: None
        }
    );
}

#[test]
fn finds_the_key_of_a_major_song() {
    let key = analyse(&song(&A_MAJOR, 1.0, 16.0)).key.unwrap();

    assert_eq!(
        key,
        Key {
            root: 9,
            minor: false
        }
    );
}

#[test]
fn finds_the_key_of_an_a_minor_chord_progression() {
    let key = analyse(&song(&A_MINOR, 1.0, 16.0)).key.unwrap();

    assert_eq!(key.name(), "Am");
}

#[test]
fn reads_the_tuning_of_tones_played_20_cents_sharp() {
    let cents = (analyse(&song(&A_MINOR, 2f64.powf(20.0 / 1200.0), 16.0)))
        .tuning_cents
        .unwrap();

    assert!((cents - 20.0).abs() <= 3.0, "{cents}");
}

#[test]
fn reads_the_tuning_of_tones_played_30_cents_flat() {
    let cents = (analyse(&song(&A_MINOR, 2f64.powf(-30.0 / 1200.0), 16.0)))
        .tuning_cents
        .unwrap();

    assert!((cents + 30.0).abs() <= 3.0, "{cents}");
}
