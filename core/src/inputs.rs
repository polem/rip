//! An input's stereo pairs: what each is called and which one a recording takes.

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
}
