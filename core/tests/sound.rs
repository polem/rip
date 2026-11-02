use std::f32::consts::{PI, TAU};
use std::ops::Range;

use rip_core::sound::{Processor, normalising_gain};
use rip_core::{Colour, Sound};

const RATE: u32 = 44_100;

const NOTHING: Sound = Sound {
    declick: false,
    declick_sensitivity: 0.5,
    decrackle: false,
    decrackle_sensitivity: 0.0,
    rumble: false,
    rumble_hz: 20.0,
    mono_bass: false,
    mono_bass_hz: 100.0,
    normalise: true,
    colour: Colour::Neutral,
    intensity: 1.0,
    deess: false,
    deess_intensity: 1.0,
};

fn sine(hz: f32, amplitude: f32, seconds: f32) -> Vec<[f32; 2]> {
    (0..(seconds * RATE as f32) as usize)
        .map(|i| [amplitude * (i as f32 * hz * TAU / RATE as f32).sin(); 2])
        .collect()
}

/// Fed in blocks of 1000 frames, as export does.
fn process(sound: &Sound, frames: &[[f32; 2]]) -> (Vec<[f32; 2]>, usize) {
    let mut processor = Processor::new(RATE, sound);
    let mut out = Vec::new();
    for block in frames.chunks(1000) {
        processor.process(block, &mut out);
    }
    processor.finish(&mut out);
    (out, processor.clicks())
}

fn left(frames: &[[f32; 2]]) -> Vec<f32> {
    frames.iter().map(|f| f[0]).collect()
}

fn rms_db(samples: &[f32]) -> f32 {
    let mean = samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32;
    10.0 * mean.log10()
}

/// Pink noise at about −20 dBFS: white xorshift noise through Paul Kellet's filter.
fn pink(seconds: usize) -> Vec<[f32; 2]> {
    let mut state = 0x2545_f491_u32;
    let mut b = [0f32; 3];
    (0..seconds * RATE as usize)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let white = state as f32 / u32::MAX as f32 - 0.5;
            b[0] = 0.99765 * b[0] + white * 0.0990460;
            b[1] = 0.96300 * b[1] + white * 0.2965164;
            b[2] = 0.57000 * b[2] + white * 1.0526913;
            [0.1 * (b[0] + b[1] + b[2] + white * 0.1848); 2]
        })
        .collect()
}

/// The level of the band around `hz`, by Goertzel over successive 4096-frame windows.
fn band_db(frames: &[[f32; 2]], hz: f32) -> f32 {
    let samples = left(frames);
    let k = (TAU * hz / RATE as f32).cos() * 2.0;
    let power: f32 = (samples.as_chunks::<4096>().0.iter())
        .map(|window| {
            let (mut s1, mut s2) = (0f32, 0f32);
            for x in window {
                (s1, s2) = (x + k * s1 - s2, s1);
            }
            s1 * s1 + s2 * s2 - k * s1 * s2
        })
        .sum();
    10.0 * power.log10()
}

fn colour_change_db(colour: Colour, hz: f32) -> f32 {
    let noise = pink(10);
    let coloured = process(&Sound { colour, ..NOTHING }, &noise).0;
    // Several neighbouring frequencies, so the noise's own spectrum averages out.
    let band = |frames: &[[f32; 2]]| {
        let power: f32 = (0..8)
            .map(|i| 10f32.powf(band_db(frames, hz * (1.0 + 0.02 * i as f32)) / 10.0))
            .sum();
        10.0 * power.log10()
    };
    band(&coloured) - band(&noise)
}

#[test]
fn a_dc_offset_is_removed() {
    let offset: Vec<_> = sine(1000.0, 0.25, 4.0)
        .into_iter()
        .map(|[l, r]| [l + 0.1, r + 0.1])
        .collect();

    let (out, _) = process(&Sound::default(), &offset);

    let tail = left(&out[3 * RATE as usize..]);
    let mean = tail.iter().sum::<f32>() / tail.len() as f32;
    assert!(mean.abs() < 1e-4, "mean {mean}");
}

fn steady_db(frames: &[[f32; 2]]) -> [f32; 2] {
    let steady = &frames[2 * RATE as usize..];
    [0, 1].map(|c| rms_db(&steady.iter().map(|f| f[c]).collect::<Vec<_>>()))
}

fn steady_change_db(sound: &Sound, frames: &[[f32; 2]]) -> [f32; 2] {
    let [before, after] = [frames, &process(sound, frames).0].map(steady_db);
    [after[0] - before[0], after[1] - before[1]]
}

#[test]
fn the_rumble_filter_is_3_db_down_at_its_cutoff_and_12_db_an_octave_below_while_1_khz_passes() {
    for hz in [20.0, 30.0] {
        let rumble = Sound {
            rumble: true,
            rumble_hz: hz,
            ..NOTHING
        };

        let [cutoff, _] = steady_change_db(&rumble, &sine(hz, 0.5, 4.0));
        let [octave_below, _] = steady_change_db(&rumble, &sine(hz / 2.0, 0.5, 4.0));
        let [tone, _] = steady_change_db(&rumble, &sine(1000.0, 0.5, 4.0));

        // The DC filter's 5 Hz corner takes up to 1 dB more an octave below 20 Hz.
        assert!((-3.5..-2.9).contains(&cutoff), "{hz} Hz: {cutoff}");
        assert!(
            (-13.5..-12.0).contains(&octave_below),
            "{hz} Hz: {octave_below}"
        );
        assert!(tone.abs() < 0.1, "{hz} Hz: {tone}");
    }
}

const MONO_BASS: Sound = Sound {
    mono_bass: true,
    ..NOTHING
};

fn panned(frames: Vec<[f32; 2]>, right: f32) -> Vec<[f32; 2]> {
    frames.into_iter().map(|[l, _]| [l, right * l]).collect()
}

#[test]
fn mono_bass_removes_anti_phase_bass_below_its_crossover() {
    let [left, right] = steady_change_db(&MONO_BASS, &panned(sine(40.0, 0.5, 4.0), -1.0));

    assert!(left < -30.0 && right < -30.0, "{left} {right}");
}

#[test]
fn mono_bass_leaves_in_phase_bass_and_a_one_sided_tone_above_its_crossover_unchanged() {
    let bass = steady_change_db(&MONO_BASS, &sine(40.0, 0.5, 4.0));
    let one_sided = process(&MONO_BASS, &panned(sine(1000.0, 0.5, 4.0), 0.0)).0;

    assert!(bass.iter().all(|db| db.abs() < 0.1), "{bass:?}");
    let [left, right] = steady_db(&one_sided);
    assert!(
        (left - steady_db(&sine(1000.0, 0.5, 4.0))[0]).abs() < 0.1,
        "{left}"
    );
    assert!(right < -60.0, "{right}");
}

#[test]
fn a_click_in_a_sine_is_repaired() {
    let clean = sine(1000.0, 0.5, 1.0);
    let mut clicked = clean.clone();
    for (i, x) in [0.6, -0.4, 0.3].into_iter().enumerate() {
        clicked[22_050 + i][0] += x;
        clicked[22_050 + i][1] += x;
    }
    let declick = Sound {
        declick: true,
        ..NOTHING
    };

    let (out, clicks) = process(&declick, &clicked);

    assert_eq!(clicks, 2);
    assert_eq!(out.len(), clicked.len());
    let error = (22_000..22_100)
        .map(|i| (out[i][0] - clean[i][0]).abs())
        .fold(0.0, f32::max);
    assert!(error < 0.01, "error {error}");
}

#[test]
fn clicks_in_a_low_tone_are_each_repaired_once_and_never_louder() {
    let mut clicked = sine(400.0, 0.2, 2.0);
    for frame in clicked.iter_mut().skip(2205).step_by(4410) {
        frame[0] += 0.3;
        frame[1] += 0.3;
    }
    let declick = Sound {
        declick: true,
        ..NOTHING
    };

    let (out, clicks) = process(&declick, &clicked);

    assert_eq!(clicks, 40);
    let peak = (out.as_flattened().iter()).fold(0f32, |p, x| p.max(x.abs()));
    assert!(peak < 0.21, "peak {peak}");
}

#[test]
fn a_drum_hit_is_left_untouched() {
    let mut state = 0x9e37_79b9_u32;
    let mut drum = sine(200.0, 0.2, 1.0);
    for (t, frame) in drum[22_050..].iter_mut().enumerate() {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let noise = state as f32 / u32::MAX as f32 - 0.5;
        let hit = 1.2 * noise * (-(t as f32) / (0.03 * RATE as f32)).exp();
        frame[0] += hit;
        frame[1] += hit;
    }

    let (out, clicks) = process(
        &Sound {
            declick: true,
            ..NOTHING
        },
        &drum,
    );

    assert_eq!(clicks, 0);
    assert_eq!(out, drum);
}

#[test]
fn a_higher_declick_sensitivity_repairs_fainter_clicks() {
    let mut clicked = sine(400.0, 0.2, 2.0);
    for (k, frame) in clicked.iter_mut().skip(2205).step_by(4410).enumerate() {
        frame[0] += 0.01 * (k + 1) as f32;
        frame[1] += 0.01 * (k + 1) as f32;
    }
    let at = |declick_sensitivity| {
        let sound = Sound {
            declick: true,
            declick_sensitivity,
            ..NOTHING
        };
        process(&sound, &clicked).1
    };

    let (low, default, high) = (at(0.0), at(0.5), at(1.0));

    assert!(low < default && default < high, "{low} {default} {high}");
}

#[test]
fn removed_clicks_are_the_input_minus_the_declicked_output() {
    let mut clicked = sine(400.0, 0.2, 2.0);
    for frame in clicked.iter_mut().skip(2205).step_by(4410) {
        frame[0] += 0.3;
        frame[1] += 0.3;
    }
    let declick = Sound {
        declick: true,
        ..NOTHING
    };
    let (declicked, _) = process(&declick, &clicked);
    let mut processor = Processor::removed_clicks(RATE, &NOTHING);
    let mut removed = Vec::new();
    for block in clicked.chunks(1000) {
        processor.process(block, &mut removed);
    }
    processor.finish(&mut removed);

    let difference: Vec<_> = (clicked.iter().zip(&declicked))
        .map(|(i, o)| [i[0] - o[0], i[1] - o[1]])
        .collect();
    assert_eq!(removed, difference);
}

#[test]
fn normalisation_brings_the_peak_to_minus_1_dbfs() {
    let quiet = sine(1000.0, 0.25, 1.0);
    let sound = Sound::default();
    let (measured, _) = process(&sound, &quiet);
    let peak = (measured.as_flattened().iter()).fold(0f32, |p, x| p.max(x.abs()));

    let mut processor = Processor::new(RATE, &sound).with_gain(normalising_gain(peak));
    let mut out = Vec::new();
    processor.process(&quiet, &mut out);
    processor.finish(&mut out);

    let peak = (out.as_flattened().iter()).fold(0f32, |p, x| p.max(x.abs()));
    assert!((20.0 * peak.log10() + 1.0).abs() < 1e-3, "peak {peak}");
}

#[test]
fn warm_lifts_the_low_mids_and_softens_the_highs_by_at_most_3_db() {
    let low = colour_change_db(Colour::Warm, 100.0);
    let high = colour_change_db(Colour::Warm, 15_000.0);

    assert!(0.5 < low && low <= 3.0, "low {low}");
    assert!((-3.0..-0.5).contains(&high), "high {high}");
}

#[test]
fn bright_lifts_the_air_by_at_most_3_db() {
    let high = colour_change_db(Colour::Bright, 15_000.0);

    assert!(0.5 < high && high <= 3.0, "high {high}");
}

#[test]
fn club_lifts_the_bass_by_at_most_3_db() {
    let low = colour_change_db(Colour::Club, 50.0);

    assert!(0.5 < low && low <= 3.0, "low {low}");
}

const PUNCH: Sound = Sound {
    colour: Colour::Punch,
    ..NOTHING
};

#[test]
fn punch_turns_down_swells_against_the_music_around_them() {
    // 150 ms 12 dB swells every 2 s, rising over 40 ms: slower than the attack.
    let swells: Vec<_> = (pink(10).into_iter().enumerate())
        .map(|(i, frame)| {
            let t = (i % (2 * RATE as usize)) as f32 / RATE as f32;
            let rise = (t / 0.04).min(1.0).min((0.19 - t) / 0.04).max(0.0);
            frame.map(|x| x * (1.0 + 3.0 * rise))
        })
        .collect();
    // The last swell's steady top, and the music after it.
    let contrast_db = |frames: &[[f32; 2]]| {
        let swell = 8 * RATE as usize;
        rms_db(&left(&frames[swell + 2000..swell + 7000]))
            - rms_db(&left(&frames[swell + 20_000..swell + 80_000]))
    };

    let (out, _) = process(&PUNCH, &swells);

    let lowered = contrast_db(&swells) - contrast_db(&out);
    assert!(lowered > 0.5, "{lowered}");
}

/// The level of `quiet` after `loud`, both processed and normalised as export does.
fn normalised_quiet_db(sound: &Sound, loud: &[[f32; 2]], quiet: &[[f32; 2]]) -> f32 {
    let track = [loud, quiet].concat();
    let (measured, _) = process_at_96_khz(sound, &track, 1.0);
    let peak = (measured.as_flattened().iter()).fold(0f32, |p, x| p.max(x.abs()));
    let (out, _) = process_at_96_khz(sound, &track, normalising_gain(peak));
    rms_db(&left(&out[loud.len()..]))
}

#[test]
fn punch_raises_a_quiet_passage_after_loud_music_by_at_most_1_db_once_normalised() {
    let loud = [house(0.9), house(0.9)].concat();
    let quiet = house(0.009);

    let raised =
        normalised_quiet_db(&PUNCH, &loud, &quiet) - normalised_quiet_db(&NOTHING, &loud, &quiet);

    assert!((0.0..=1.0).contains(&raised), "{raised}");
}

#[test]
fn punch_without_normalising_keeps_a_track_peaking_at_full_scale_under_minus_1_dbfs() {
    let house = [house(1.0), house(1.0)].concat();
    let peak = (house.as_flattened().iter()).fold(0f32, |p, x| p.max(x.abs()));
    let loud: Vec<_> = (house.iter()).map(|f| f.map(|x| x * 0.99 / peak)).collect();

    let sound = Sound {
        normalise: false,
        ..PUNCH
    };

    let (out, _) = process_at_96_khz(&sound, &loud, 1.0);

    let peak = (out.as_flattened().iter()).fold(0f32, |p, x| p.max(x.abs()));
    assert_eq!(out.len(), loud.len());
    assert!(peak <= 10f32.powf(-1.0 / 20.0), "{peak}");
}

const WIDE: Sound = Sound {
    colour: Colour::Wide,
    ..NOTHING
};

#[test]
fn wide_leaves_mono_content_unchanged() {
    let noise = pink(1);

    let (out, _) = process(&WIDE, &noise);

    assert_eq!(out, noise);
}

#[test]
fn wide_raises_the_side_by_up_to_2_db_between_300_hz_and_8_khz_but_not_the_bass_or_the_top_octave()
{
    let side = |hz: f32| steady_change_db(&WIDE, &panned(sine(hz, 0.5, 4.0), -1.0))[0];

    let (bass, middle, top) = (side(100.0), side(2000.0), side(16_000.0));

    assert!((1.5..=2.0).contains(&middle), "{middle}");
    assert!(bass.abs() < 0.3, "{bass}");
    assert!(top.abs() < 0.3, "{top}");
}

#[test]
fn neutral_without_processing_is_a_bit_identical_passthrough() {
    let noise = pink(1);

    let (out, _) = process(&NOTHING, &noise);

    assert_eq!(out, noise);
}

/// linear prediction took for clicks.
/// the declicker takes for clicks.
fn house(level: f32) -> Vec<[f32; 2]> {
    let rate = 96_000.0;
    let sixteenth = (rate * 60.0 / 125.0 / 4.0) as usize;
    let mut state = 0x9e37_79b9_u32;
    (0..32 * sixteenth)
        .map(|i| {
            let t = i as f32 / rate;
            let since_beat = (i % (4 * sixteenth)) as f32 / rate;
            let since_hat = (i % sixteenth) as f32 / rate;
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let noise = state as f32 / u32::MAX as f32 - 0.5;
            let kick = (-since_beat / 0.08).exp()
                * (TAU * (50.0 + 100.0 * (-since_beat / 0.02).exp()) * since_beat).sin();
            let bass = (TAU * 55.0 * t).sin();
            let hat = noise * noise * noise * 8.0 * (-since_hat / 0.04).exp();
            let x = level * (0.5 * kick + 0.3 * bass + 0.2 * hat);
            [x, 0.9 * x]
        })
        .collect()
}

fn process_at_96_khz(sound: &Sound, frames: &[[f32; 2]], gain: f32) -> (Vec<[f32; 2]>, usize) {
    let mut processor = Processor::new(96_000, sound).with_gain(gain);
    let mut out = Vec::new();
    for block in frames.chunks(4096) {
        processor.process(block, &mut out);
    }
    processor.finish(&mut out);
    (out, processor.clicks())
}

#[test]
fn the_default_sound_declicks_but_leaves_spiky_hi_hats_over_kick_and_bass_to_the_rumble_filter_and_mono_bass_alone()
 {
    let music = house(0.9);
    let filters = Sound {
        rumble: true,
        mono_bass: true,
        ..NOTHING
    };

    let (out, clicks) = process_at_96_khz(&Sound::default(), &music, 1.0);

    assert!(Sound::default().declick);
    assert_eq!(clicks, 0);
    assert_eq!(out, process_at_96_khz(&filters, &music, 1.0).0);
}

#[test]
fn the_full_chain_on_loud_kick_and_bass_peaks_at_minus_1_dbfs_without_clipping() {
    let music = house(1.0);
    let sound = Sound {
        declick: true,
        ..Sound::default()
    };
    let (measured, _) = process_at_96_khz(&sound, &music, 1.0);
    let peak = (measured.as_flattened().iter()).fold(0f32, |p, x| p.max(x.abs()));

    let (out, _) = process_at_96_khz(&sound, &music, normalising_gain(peak));

    let peak = (out.as_flattened().iter()).fold(0f32, |p, x| p.max(x.abs()));
    assert!((20.0 * peak.log10() + 1.0).abs() < 1e-3, "peak {peak}");
}

const DECLICK: Sound = Sound {
    declick: true,
    ..NOTHING
};

fn declick_at_96_khz_in_blocks_of(block: usize, frames: &[[f32; 2]]) -> (Vec<[f32; 2]>, usize) {
    let mut processor = Processor::new(96_000, &DECLICK);
    let mut out = Vec::new();
    for block in frames.chunks(block) {
        processor.process(block, &mut out);
    }
    processor.finish(&mut out);
    (out, processor.clicks())
}

/// At 96 kHz between `house`'s hi-hats: a 0.1 ms impulse, a 0.3 ms crackle at 9 kHz, and a 0.2 ms spike ringing
/// at 4 kHz for a millisecond.
fn add_clicks(frames: &mut [[f32; 2]]) -> [usize; 3] {
    let at = [66_600, 181_800, 297_000];
    let mut click = |start: usize, shape: &[f32]| {
        for (frame, x) in frames[start..].iter_mut().zip(shape) {
            frame[0] += x;
            frame[1] += 0.8 * x;
        }
    };
    click(at[0], &[0.4; 10]);
    let crackle: Vec<f32> = (0..30)
        .map(|i| 0.3 * (TAU * i as f32 / 60.0).sin() * (TAU * 9000.0 * i as f32 / 96_000.0).sin())
        .collect();
    click(at[1], &crackle);
    let ringing: Vec<f32> = (0..96)
        .map(|i| {
            let t = i as f32 / 96_000.0;
            if i < 20 {
                0.3
            } else {
                0.2 * (-t / 3e-4).exp() * (TAU * 4000.0 * t).sin()
            }
        })
        .collect();
    click(at[2], &ringing);
    at
}

#[test]
fn clicks_in_music_are_repaired_and_the_rest_left_untouched() {
    let music = house(0.5);
    let mut clicked = music.clone();
    let at = add_clicks(&mut clicked);

    let (out, _) = declick_at_96_khz_in_blocks_of(4096, &clicked);

    let near = |i: usize| at.iter().any(|&a| (a - 300..a + 400).contains(&i));
    for (i, (out, clean)) in out.iter().zip(&music).enumerate() {
        if near(i) {
            let error = (out[0] - clean[0]).abs().max((out[1] - clean[1]).abs());
            assert!(error < 0.05, "error {error} at {i}");
        } else {
            assert_eq!(out, clean, "at {i}");
        }
    }
}

#[test]
fn the_declicker_answers_the_same_whatever_the_blocks() {
    let mut clicked = house(0.5);
    add_clicks(&mut clicked);

    let whole = declick_at_96_khz_in_blocks_of(4096, &clicked);

    assert_eq!(whole.0.len(), clicked.len());
    assert_eq!(declick_at_96_khz_in_blocks_of(1, &clicked), whole);
    assert_eq!(declick_at_96_khz_in_blocks_of(1000, &clicked), whole);
}

const DEESS: Sound = Sound {
    deess: true,
    ..NOTHING
};

/// Four syllables at 44.1 kHz: a 300 ms vowel on 150 Hz, then a 150 ms "s" of tones between 5 and 10 kHz, with the
/// middles of the vowels and of the esses.
fn speech() -> (Vec<[f32; 2]>, [Vec<Range<usize>>; 2]) {
    let ms = |ms: usize| ms * RATE as usize / 1000;
    let (vowel, ess) = (ms(300), ms(150));
    let mut state = 0x2545_f491_u32;
    let phases: Vec<f32> = (0..40)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            TAU * state as f32 / u32::MAX as f32
        })
        .collect();
    let mut frames = Vec::new();
    let (mut vowels, mut esses) = (Vec::new(), Vec::new());
    for _ in 0..4 {
        let start = frames.len();
        frames.extend((0..vowel).map(|i| {
            let t = (start + i) as f32 / RATE as f32;
            [(1..=24)
                .map(|k| 0.1 / k as f32 * (TAU * 150.0 * k as f32 * t).sin())
                .sum(); 2]
        }));
        vowels.push(start + ms(100)..start + vowel - ms(20));
        let start = frames.len();
        frames.extend((0..ess).map(|i| {
            let t = (start + i) as f32 / RATE as f32;
            let fade = (i.min(ess - i) as f32 / ms(15) as f32).min(1.0);
            let hiss: f32 = (phases.iter().enumerate())
                .map(|(k, phase)| (TAU * (5000.0 + 125.0 * k as f32) * t + phase).sin())
                .sum();
            [0.014 * fade * hiss; 2]
        }));
        esses.push(start + ms(20)..start + ess - ms(20));
    }
    (frames, [vowels, esses])
}

fn change_db(before: &[[f32; 2]], after: &[[f32; 2]]) -> f32 {
    rms_db(&left(after)) - rms_db(&left(before))
}

#[test]
fn sibilant_bursts_are_cut_by_at_least_4_db_at_full_intensity_while_the_vowels_keep_their_level() {
    let (voice, [vowels, esses]) = speech();

    let (out, _) = process(&DEESS, &voice);

    for ess in esses {
        let change = change_db(&voice[ess.clone()], &out[ess]);
        assert!(change <= -4.0, "ess {change}");
    }
    for vowel in vowels {
        let change = change_db(&voice[vowel.clone()], &out[vowel]);
        assert!(change.abs() < 0.5, "vowel {change}");
    }
}

/// Twice differentiated, kick and bass fall away and the hats' highs are what is left.
fn highs(frames: &[[f32; 2]]) -> Vec<[f32; 2]> {
    (frames.windows(3))
        .map(|w| [0, 1].map(|c| w[2][c] - 2.0 * w[1][c] + w[0][c]))
        .collect()
}

#[test]
fn dense_hi_hats_over_kick_and_bass_are_not_de_essed() {
    let music = house(0.9);
    let sixteenth = (96_000.0 * 60.0 / 125.0 / 4.0) as usize;

    let (out, _) = process_at_96_khz(&DEESS, &music, 1.0);

    let (before, after) = (highs(&music), highs(&out));
    for hat in (0..before.len() - sixteenth).step_by(sixteenth) {
        let change = change_db(&before[hat..hat + sixteenth], &after[hat..hat + sixteenth]);
        assert!(change.abs() < 0.5, "hat at {hat}: {change}");
    }
}

#[test]
fn de_essing_off_is_a_bit_identical_passthrough_whatever_its_intensity() {
    let (voice, _) = speech();
    let off = Sound {
        deess: false,
        deess_intensity: 1.0,
        ..NOTHING
    };

    let (out, _) = process(&off, &voice);

    assert_eq!(out, voice);
}

#[test]
fn declicked_and_de_essed_music_comes_out_as_long_and_the_same_whatever_the_blocks() {
    let mut clicked = house(0.5);
    add_clicks(&mut clicked);
    let both = Sound {
        declick: true,
        ..DEESS
    };
    let in_blocks_of = |block: usize| {
        let mut processor = Processor::new(96_000, &both);
        let mut out = Vec::new();
        for block in clicked.chunks(block) {
            processor.process(block, &mut out);
        }
        processor.finish(&mut out);
        out
    };

    let whole = in_blocks_of(4096);

    assert_eq!(whole.len(), clicked.len());
    assert_eq!(in_blocks_of(1), whole);
    assert_eq!(in_blocks_of(1000), whole);
}

const DECRACKLE: Sound = Sound {
    decrackle: true,
    decrackle_sensitivity: 0.5,
    ..NOTHING
};

fn decrackle_at_96_khz_in_blocks_of(block: usize, frames: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut processor = Processor::new(96_000, &DECRACKLE);
    let mut out = Vec::new();
    for block in frames.chunks(block) {
        processor.process(block, &mut out);
    }
    processor.finish(&mut out);
    out
}

/// An A major chord at 96 kHz, as long as `house`.
fn chord() -> Vec<[f32; 2]> {
    (0..32 * 11_520)
        .map(|i| {
            let t = i as f32 / 96_000.0;
            let x: f32 = [220.0, 277.2, 329.6]
                .iter()
                .map(|hz| 0.15 * (TAU * hz * t).sin())
                .sum();
            [x, 0.9 * x]
        })
        .collect()
}

/// Thirty-one half-sine impulses of 20 to 60 µs at 96 kHz, alternately up and down, about 15 dB above the chord's
/// highs, each late in one of `house`'s sixteenths, where its hat has faded.
fn add_crackle(frames: &mut [[f32; 2]]) -> Vec<Range<usize>> {
    (1..=31)
        .map(|k| {
            let (start, width) = (k * 11_520 - 1_500, 2 + k % 5);
            let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
            for (i, frame) in frames[start..start + width].iter_mut().enumerate() {
                let x = sign * 0.04 * (PI * (i + 1) as f32 / (width + 1) as f32).sin();
                frame[0] += x;
                frame[1] += 0.75 * x;
            }
            start..start + width
        })
        .collect()
}

fn error_db(out: &[[f32; 2]], clean: &[[f32; 2]], at: &[Range<usize>]) -> f32 {
    let error: f32 = (at.iter().flat_map(|a| a.start - 50..a.end + 50))
        .map(|i| (out[i][0] - clean[i][0]).powi(2) + (out[i][1] - clean[i][1]).powi(2))
        .sum();
    10.0 * error.log10()
}

#[test]
fn crackle_over_a_chord_is_reduced_by_at_least_10_db() {
    let music = chord();
    let mut crackled = music.clone();
    let at = add_crackle(&mut crackled);

    let out = decrackle_at_96_khz_in_blocks_of(4096, &crackled);

    let reduction = error_db(&out, &music, &at) - error_db(&crackled, &music, &at);
    assert!(reduction <= -10.0, "reduced by {reduction} dB");
}

/// `house` with a snare on the second and fourth beats: spiky noise and a 180 Hz body.
fn house_with_snares() -> Vec<[f32; 2]> {
    let beat = (96_000.0 * 60.0 / 125.0) as usize;
    let mut state = 0x6a09_e667_u32;
    let mut music = house(0.7);
    for (i, frame) in music.iter_mut().enumerate() {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let noise = state as f32 / u32::MAX as f32 - 0.5;
        let t = ((i + beat) % (2 * beat)) as f32 / 96_000.0;
        let snare =
            8.0 * noise.powi(3) * (-t / 0.05).exp() + (TAU * 180.0 * t).sin() * (-t / 0.1).exp();
        frame[0] += 0.3 * snare;
        frame[1] += 0.25 * snare;
    }
    music
}

#[test]
fn spiky_hi_hats_and_snares_over_kick_and_bass_are_left_within_minus_60_db() {
    let music = house_with_snares();

    let out = decrackle_at_96_khz_in_blocks_of(4096, &music);

    let residual: Vec<f32> = (out.iter().zip(&music)).map(|(o, m)| o[0] - m[0]).collect();
    let db = rms_db(&residual) - rms_db(&left(&music));
    assert!(db < -60.0, "residual {db} dB");
}

#[test]
fn decrackle_off_is_a_bit_identical_passthrough_whatever_its_sensitivity() {
    let mut crackled = house(0.5);
    add_crackle(&mut crackled);
    let off = Sound {
        decrackle: false,
        decrackle_sensitivity: 1.0,
        ..NOTHING
    };

    let out = process_at_96_khz(&off, &crackled, 1.0).0;

    assert_eq!(out, crackled);
}

#[test]
fn the_decrackler_answers_the_same_whatever_the_blocks() {
    let mut crackled = house(0.5);
    add_crackle(&mut crackled);

    let whole = decrackle_at_96_khz_in_blocks_of(4096, &crackled);

    assert_eq!(whole.len(), crackled.len());
    assert_eq!(decrackle_at_96_khz_in_blocks_of(1, &crackled), whole);
    assert_eq!(decrackle_at_96_khz_in_blocks_of(1000, &crackled), whole);
}

fn decrackle_at_48_khz_in_blocks_of(block: usize, frames: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut processor = Processor::new(48_000, &DECRACKLE);
    let mut out = Vec::new();
    for block in frames.chunks(block) {
        processor.process(block, &mut out);
    }
    processor.finish(&mut out);
    out
}

/// Two seconds of a run-out's groove noise at 48 kHz: about −60 dBFS, its steps under −75.
fn groove() -> Vec<[f32; 2]> {
    let mut state = 0x3c6e_f372_u32;
    let mut groove = 0f32;
    (0..2 * 48_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            groove = 0.995 * groove + 0.000_3 * (state as f32 / u32::MAX as f32 - 0.5);
            [groove, 0.9 * groove]
        })
        .collect()
}

/// A 1 ms pop peaking at −40 dBFS, from `at`: a step up, a slide through zero, and a step back.
fn add_pop(frames: &mut [[f32; 2]], at: usize) {
    for (k, frame) in frames[at..at + 48].iter_mut().enumerate() {
        let x = 0.01 * (1.0 - 1.5 * k as f32 / 47.0);
        frame[0] += x;
        frame[1] += 0.8 * x;
    }
}

#[test]
fn a_one_millisecond_pop_in_groove_noise_is_repaired_and_nothing_else_whatever_the_blocks() {
    let clean = groove();
    let mut popped = clean.clone();
    add_pop(&mut popped, 48_000);

    let out = decrackle_at_48_khz_in_blocks_of(1000, &popped);

    let left = (48_000..48_048).map(|i| (out[i][0] - clean[i][0]).abs());
    let worst = left.fold(0f32, f32::max);
    assert!(worst < 0.003, "{worst} of the pop's 0.01 left");
    let elsewhere = (0..out.len())
        .filter(|&i| out[i] != popped[i] && !(47_900..48_150).contains(&i))
        .count();
    assert_eq!(elsewhere, 0, "frames changed away from the pop");
    assert_eq!(decrackle_at_48_khz_in_blocks_of(1, &popped), out);
}

/// A soft kick in a quiet passage: a 60 Hz cosine from −42 dBFS, struck at once and fading over 30 ms, its steps as
/// low as the groove's but its first.
#[test]
fn a_soft_kick_after_a_quiet_passage_is_untouched() {
    let mut frames = groove();
    for (k, frame) in frames[48_000..60_000].iter_mut().enumerate() {
        let t = k as f32 / 48_000.0;
        let x = 0.008 * (-t / 0.03).exp() * (TAU * 60.0 * t).cos();
        frame[0] += x;
        frame[1] += 0.9 * x;
    }

    let out = decrackle_at_48_khz_in_blocks_of(1000, &frames);

    assert_eq!(out, frames);
}

#[test]
fn a_quiet_low_pulse_train_is_untouched() {
    let mut frames = groove();
    for n in 0..80 {
        add_pop(&mut frames, 24_000 + (n as f32 * 48_000.0 / 78.0) as usize);
    }

    let out = decrackle_at_48_khz_in_blocks_of(1000, &frames);

    assert_eq!(out, frames);
}

#[test]
fn a_pop_in_groove_noise_at_96_khz_is_repaired_and_nothing_else_whatever_the_blocks() {
    let clean: Vec<[f32; 2]> = groove().into_iter().flat_map(|f| [f, f]).collect();
    let mut popped = clean.clone();
    for (k, frame) in popped[96_000..96_096].iter_mut().enumerate() {
        let x = 0.01 * (1.0 - 1.5 * k as f32 / 95.0);
        frame[0] += x;
        frame[1] += 0.8 * x;
    }

    let out = decrackle_at_96_khz_in_blocks_of(4096, &popped);

    let left = (96_000..96_096).map(|i| (out[i][0] - clean[i][0]).abs());
    let worst = left.fold(0f32, f32::max);
    assert!(worst < 0.003, "{worst} of the pop's 0.01 left");
    let elsewhere = (0..out.len())
        .filter(|&i| out[i] != popped[i] && !(95_800..96_300).contains(&i))
        .count();
    assert_eq!(elsewhere, 0, "frames changed away from the pop");
    assert_eq!(decrackle_at_96_khz_in_blocks_of(1, &popped), out);
}
