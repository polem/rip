//! An input's stereo pairs and rate: what each pair is called, which one a recording takes and at what rate.

use std::cmp::Reverse;
use std::collections::HashMap;

/// Higher rates only make larger files of a record.
pub const MAX_RATE: u32 = 96_000;

/// An interface whose channels' inputs are known.
struct Known {
    /// Lowercase, within the name the system gives it.
    name: &'static str,
    channels: u16,
    pairs: &'static [&'static str],
    /// Its pairs whose input a switch sets to phono, by the input's letter.
    phono: &'static [(u16, char)],
    /// The pair a turntable or a recording is likeliest on.
    default: u16,
}

const KNOWN: [Known; 4] = [
    // Channels 1–2 are its main line input; its inputs A, on 3–4, and B, on 5–6, take a turntable through their
    // phono preamps.
    Known {
        name: "traktor audio 6",
        channels: 6,
        pairs: &["Main (line)", "A (line/phono)", "B (line/phono)"],
        phono: &[(1, 'A'), (2, 'B')],
        default: 1,
    },
    Known {
        name: "scarlett 4i4",
        channels: 6,
        pairs: &["Inputs 1–2", "Inputs 3–4", "Loopback"],
        phono: &[],
        default: 0,
    },
    Known {
        name: "scarlett 18i8",
        channels: 20,
        pairs: &[
            "Inputs 1–2",
            "Inputs 3–4",
            "Inputs 5–6",
            "Inputs 7–8",
            "S/PDIF",
            "Loopback",
            "ADAT 1–2",
            "ADAT 3–4",
            "ADAT 5–6",
            "ADAT 7–8",
        ],
        phono: &[],
        default: 0,
    },
    // Each USB pair sends what its channel is set to: the fifth takes the mix when set to MIX (REC OUT).
    Known {
        name: "djm-900nxs2",
        channels: 12,
        pairs: &[
            "USB 1/2 (CH 1)",
            "USB 3/4 (CH 2)",
            "USB 5/6 (CH 3)",
            "USB 7/8 (CH 4)",
            "USB 9/10 (CH 5)",
            "USB 11/12 (CH 6)",
        ],
        phono: &[],
        default: 4,
    },
];

fn known(name: &str) -> Option<&'static Known> {
    let name = name.to_lowercase();
    KNOWN.iter().find(|k| name.contains(k.name))
}

/// The pairs of an input of `channels` named `name`, the last a single channel when they are odd, as a mono input's
/// one: each named as the user `renamed` it, else after the names the system gives its `channel_names` when they tell
/// something, else after the interface's inputs when known, else after its channels.
pub fn pairs(
    name: &str,
    channels: u16,
    channel_names: &[String],
    renamed: &HashMap<u16, String>,
) -> Vec<String> {
    let known = known(name).filter(|k| k.channels == channels);
    (0..channels.div_ceil(2).max(1))
        .map(|p| {
            let first = usize::from(2 * p).min(channel_names.len());
            let names = &channel_names[first..(first + 2).min(channel_names.len())];
            (renamed.get(&p).filter(|n| !n.trim().is_empty()).cloned())
                .or_else(|| named(name, names))
                .or_else(|| known.map(|k| k.pairs[usize::from(p)].to_string()))
                .unwrap_or_else(|| match 2 * p + 2 <= channels {
                    true => format!("Inputs {}–{}", 2 * p + 1, 2 * p + 2),
                    false => format!("Input {}", 2 * p + 1),
                })
        })
        .collect()
}

/// The name of a pair whose channels the system calls `names`: "Phono A L" and "Phono A R" make "Phono A".
fn named(input: &str, names: &[String]) -> Option<String> {
    let name = match names {
        [one] => one.trim().to_string(),
        [left, right] => {
            let (left, right) = (left.trim(), right.trim());
            [("L", "R"), ("Left", "Right")]
                .into_iter()
                .find_map(|(l, r)| {
                    let stem = left.strip_suffix(l)?;
                    (stem == right.strip_suffix(r)? && stem.ends_with([' ', '-', '_']))
                        .then(|| stem.trim_end_matches([' ', '-', '_']).to_string())
                })
                .or_else(|| (left == right).then(|| left.to_string()))
                .unwrap_or_else(|| format!("{left} + {right}"))
        }
        _ => return None,
    };
    (!names.iter().any(|n| generic(input, n)) && !generic(input, &name)).then_some(name)
}

/// Whether a channel's name tells nothing of its input: "Input 3", "Channel 1", "Left", or its interface's own name
/// numbered, as iOS names a USB interface's channels.
fn generic(input: &str, name: &str) -> bool {
    let name = name
        .trim_end_matches(|c: char| c.is_ascii_digit() || c.is_whitespace())
        .to_lowercase();
    name == input.trim().to_lowercase()
        || [
            "",
            "input",
            "in",
            "channel",
            "ch",
            "analog",
            "analogue",
            "left",
            "right",
            "l",
            "r",
            "front left",
            "front right",
            "mono",
        ]
        .contains(&name.as_str())
}

/// The letter of the input pair `pair` of an interface with a phono switch, which the user may have to set.
pub fn phono_input(name: &str, pair: u16) -> Option<char> {
    let phono = known(name)?.phono;
    phono
        .iter()
        .find(|(p, _)| *p == pair)
        .map(|(_, letter)| *letter)
}

/// The pair a recording takes from an input none was chosen on: a turntable's, input A, on an Audio 6.
pub fn default_pair(name: &str) -> u16 {
    known(name).map_or(0, |k| k.default)
}

/// One frame of every channel of an input as the stereo frame of its pair `pair`, its one channel on both sides when
/// the pair is a single channel.
pub fn stereo(frame: &[f32], pair: usize) -> [f32; 2] {
    let left = frame[2 * pair];
    [left, frame.get(2 * pair + 1).copied().unwrap_or(left)]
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

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn a_traktor_audio_6s_pairs_are_named_after_its_inputs() {
        assert_eq!(
            pairs("Traktor Audio 6", 6, &[], &HashMap::new()),
            ["Main (line)", "A (line/phono)", "B (line/phono)"]
        );
        assert_eq!(phono_input("Traktor Audio 6", 0), None);
        assert_eq!(phono_input("Traktor Audio 6", 1), Some('A'));
        assert_eq!(phono_input("Traktor Audio 6", 2), Some('B'));
    }

    #[test]
    fn a_traktor_audio_6_records_its_input_a_unless_told_otherwise() {
        assert_eq!(default_pair("Traktor Audio 6"), 1);
        assert_eq!(default_pair("BlackHole 16ch"), 0);
    }

    #[test]
    fn a_djm_900nxs2_records_its_mix_pair_unless_told_otherwise() {
        let pairs = pairs("DJM-900NXS2", 12, &[], &HashMap::new());

        assert_eq!(pairs[4], "USB 9/10 (CH 5)");
        assert_eq!(default_pair("DJM-900NXS2"), 4);
    }

    #[test]
    fn a_known_interface_with_other_channels_than_known_is_named_after_its_channels() {
        assert_eq!(
            pairs("Scarlett 4i4 USB", 4, &[], &HashMap::new()),
            ["Inputs 1–2", "Inputs 3–4"]
        );
    }

    #[test]
    fn other_inputs_pairs_are_named_after_their_channels() {
        assert_eq!(
            pairs("BlackHole 16ch", 6, &[], &HashMap::new()),
            ["Inputs 1–2", "Inputs 3–4", "Inputs 5–6"]
        );
        assert_eq!(
            pairs("Komplete Audio 6", 1, &[], &HashMap::new()),
            ["Input 1"]
        );
        assert_eq!(phono_input("Komplete Audio 6", 0), None);
    }

    #[test]
    fn an_odd_inputs_last_channel_is_a_pair_of_its_own() {
        assert_eq!(
            pairs("USB Audio", 5, &[], &HashMap::new()),
            ["Inputs 1–2", "Inputs 3–4", "Input 5"]
        );
    }

    #[test]
    fn the_systems_names_of_a_pairs_channels_make_its_name() {
        let channel_names = names(&["Phono A L", "Phono A R", "Mic", "Mic", "Line In", "Aux"]);

        assert_eq!(
            pairs("Mixer", 6, &channel_names, &HashMap::new()),
            ["Phono A", "Mic", "Line In + Aux"]
        );
    }

    #[test]
    fn channels_named_after_their_number_or_interface_are_named_after_their_channels() {
        let ios = names(&["Scarlett Solo USB 1", "Scarlett Solo USB 2"]);
        let numbered = names(&["Input 1", "Input 2", "", "Channel 4"]);

        assert_eq!(
            pairs("Scarlett Solo USB", 2, &ios, &HashMap::new()),
            ["Inputs 1–2"]
        );
        assert_eq!(
            pairs("Traktor Audio 6", 6, &numbered, &HashMap::new()),
            ["Main (line)", "A (line/phono)", "B (line/phono)"]
        );
    }

    #[test]
    fn the_users_name_for_a_pair_wins() {
        let renamed = HashMap::from([(1, "Turntable".to_string())]);
        let channel_names = names(&["Phono A L", "Phono A R", "Phono B L", "Phono B R"]);

        assert_eq!(
            pairs("Mixer", 4, &channel_names, &renamed),
            ["Phono A", "Turntable"]
        );
    }

    #[test]
    fn a_single_channel_pair_takes_its_channel_on_both_sides() {
        assert_eq!(stereo(&[0.1, 0.2, 0.3], 1), [0.3, 0.3]);
        assert_eq!(stereo(&[0.1], 0), [0.1, 0.1]);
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

    #[test]
    fn an_input_taking_only_192_khz_records_at_192_khz() {
        assert_eq!(sample_rate(None, [(192_000, 192_000)]), Some(192_000));
    }
}
