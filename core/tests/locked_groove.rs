use rip_core::Level;
use rip_core::locked_groove::locked_groove;
use rip_core::split::tracks;

fn level(rms_db: f32, peak_db: f32) -> Level {
    Level {
        rms: 10f32.powf(rms_db / 20.0),
        peak: 10f32.powf(peak_db / 20.0),
    }
}

/// `seconds` at 20 levels a second of a steady `rms_db`, struck every `every` seconds from half that by a hit three levels long.
fn struck(seconds: usize, rms_db: f32, every: f32, hit: Level) -> Vec<Level> {
    let hits: Vec<usize> = (0..)
        .map(|k| ((k as f32 + 0.5) * every * 20.0).round() as usize)
        .take_while(|&h| h < seconds * 20)
        .collect();
    (0..seconds * 20)
        .map(|i| match hits.iter().any(|&h| (h..h + 3).contains(&i)) {
            true => hit,
            false => level(rms_db, rms_db + 3.0),
        })
        .collect()
}

fn music(seconds: usize) -> Vec<Level> {
    vec![level(-15.0, -10.0); seconds * 20]
}

#[test]
fn a_locked_groove_at_33_rpm_is_the_lead_out_however_loud_its_click() {
    let levels = [music(60), struck(30, -60.0, 1.8, level(-30.0, -20.0))].concat();

    let tracks = tracks(&levels, 1, levels.len() as u64, None, &[]);

    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].end, 60 * 20);
}

#[test]
fn a_locked_groove_at_45_rpm_is_found_where_it_starts() {
    let levels = [music(60), struck(30, -60.0, 4.0 / 3.0, level(-30.0, -20.0))].concat();

    assert_eq!(locked_groove(&levels, &[]), Some(60 * 20));
}

#[test]
fn a_beat_a_turn_apart_over_loud_music_is_no_locked_groove() {
    let levels = struck(120, -15.0, 1.8, level(-8.0, -1.0));

    assert_eq!(locked_groove(&levels, &[]), None);
}

#[test]
fn a_quiet_groove_heard_as_music_is_no_locked_groove() {
    let levels = [music(60), struck(30, -60.0, 1.8, level(-30.0, -20.0))].concat();

    assert_eq!(locked_groove(&levels, &[0.9; 90]), None);
}

#[test]
fn a_scratch_clicking_every_turn_between_songs_is_no_locked_groove() {
    let mut state = 0x2545_f491_u32;
    let mut hiss = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        -72.0 + 4.0 * state as f32 / u32::MAX as f32
    };
    let gap: Vec<Level> = (0..9 * 20)
        .map(|i| match i % 36 {
            0 => level(-45.0, -25.0),
            _ => {
                let db = hiss();
                level(db, db + 3.0)
            }
        })
        .collect();
    let levels = [music(60), gap, music(60)].concat();

    assert_eq!(locked_groove(&levels, &[]), None);
}
