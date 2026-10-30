//! An input's stereo pairs and rate: what each pair is called, which one a recording takes and at what rate.

use std::cmp::Reverse;

/// Higher rates only make larger files of a record.
pub const MAX_RATE: u32 = 96_000;

/// Its inputs A and B take a turntable through their phono preamps, C a line.
const AUDIO_6_PAIRS: [&str; 3] = ["A (phono/line)", "B (phono/line)", "C (line)"];

fn is_audio_6(name: &str) -> bool {
    name.to_lowercase().contains("traktor audio 6")
}

/// The pairs of an input of `channels` named `name`: a mono input has one, its channel taken on both sides.
pub fn pairs(name: &str, channels: u16) -> Vec<String> {
    if is_audio_6(name) && channels == 6 {
        return AUDIO_6_PAIRS.map(String::from).to_vec();
    }
    match channels {
        0 | 1 => vec!["Input 1".to_string()],
        _ => (0..channels / 2)
            .map(|p| format!("Inputs {}–{}", 2 * p + 1, 2 * p + 2))
            .collect(),
    }
}

/// The letter of the input pair `pair` of an interface with a phono switch, which the user may have to set.
pub fn phono_input(name: &str, pair: u16) -> Option<char> {
    (is_audio_6(name) && pair < 2).then(|| ['A', 'B'][usize::from(pair)])
}

/// One frame of every channel of an input as the stereo frame of its pair `pair`.
pub fn stereo(frame: &[f32], pair: usize) -> [f32; 2] {
    match frame {
        [mono] => [*mono; 2],
        _ => [frame[2 * pair], frame[2 * pair + 1]],
    }
}

/// The rate an input taking the rate ranges `supported` records at, never resampled: `wanted`, else the nearest it
/// takes; its highest up to `MAX_RATE` when `None`.
pub fn sample_rate(
    wanted: Option<u32>,
    supported: impl IntoIterator<Item = (u32, u32)>,
) -> Option<u32> {
    let wanted = wanted.unwrap_or(MAX_RATE);
    (supported.into_iter())
        .map(|(min, max)| wanted.clamp(min, max))
        .min_by_key(|&rate| (rate > MAX_RATE, rate.abs_diff(wanted), Reverse(rate)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_traktor_audio_6s_pairs_are_named_after_its_inputs() {
        assert_eq!(
            pairs("Traktor Audio 6", 6),
            ["A (phono/line)", "B (phono/line)", "C (line)"]
        );
        assert_eq!(phono_input("Traktor Audio 6", 1), Some('B'));
        assert_eq!(phono_input("Traktor Audio 6", 2), None);
    }

    #[test]
    fn other_inputs_pairs_are_named_after_their_channels() {
        assert_eq!(
            pairs("BlackHole 16ch", 6),
            ["Inputs 1–2", "Inputs 3–4", "Inputs 5–6"]
        );
        assert_eq!(pairs("Komplete Audio 6", 1), ["Input 1"]);
        assert_eq!(phono_input("Komplete Audio 6", 0), None);
    }

    #[test]
    fn an_input_without_the_chosen_rate_records_at_the_nearest_it_takes() {
        let supported = [(44_100, 44_100), (88_200, 88_200), (192_000, 192_000)];

        assert_eq!(sample_rate(Some(48_000), supported), Some(44_100));
    }

    #[test]
    fn an_inputs_best_rate_is_its_highest_up_to_96_khz() {
        let supported = [(44_100, 44_100), (48_000, 48_000), (192_000, 192_000)];

        assert_eq!(sample_rate(None, supported), Some(48_000));
    }
}
