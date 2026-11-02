//! Whether a side played at the speed it was cut at, from its tracks' tuning, tempi and release durations:
//! reported, never corrected.

use serde::{Deserialize, Serialize};

use crate::album::{Side, side_name};

/// Lasting this much longer or shorter than the release says, a side is worth a warning: tuning alone is
/// too often off by a few per cent for reasons other than the turntable.
const LENGTH_WARNING: f64 = 0.2;
/// How close two estimates of the ratio agree: release durations are rounded to the second, and a cut point
/// may not fall where the release's does.
const AGREEMENT: f64 = 0.01;
/// 45 RPM over 33⅓.
const RPM_RATIO: f64 = 1.35;
const RPM_TOLERANCE: f64 = 0.03;
/// How far, in BPM, corrected tempi sit from round ones to vouch for a ratio.
const ROUND_BPM: f64 = 0.15;
/// How much each signal vouches for the ratio on its own: tempi are often not round, whatever the speed.
const TUNING_CONFIDENCE: f32 = 0.6;
const DURATIONS_CONFIDENCE: f32 = 0.6;
const TEMPO_CONFIDENCE: f32 = 0.2;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpeedCheck {
    /// The speed played over the speed cut: above 1 when too fast.
    pub ratio: f64,
    pub confidence: f32,
    /// Played at 33⅓ RPM for 45, or the other way round.
    pub wrong_rpm: bool,
    /// The release's durations over the measured ones, when it gives any: below 1 when the side lasts longer.
    #[serde(default)]
    pub lengths: Option<f64>,
}

impl SpeedCheck {
    /// Why side `side` may not sound as cut, when it is worth telling the user.
    pub fn warning(&self, side: usize) -> Option<String> {
        let name = side_name(side);
        if self.wrong_rpm {
            let (played, cut) = if self.ratio > 1.0 { (45, 33) } else { (33, 45) };
            return Some(format!(
                "Side {name} was likely played at {played} instead of {cut}"
            ));
        }
        let lengths = self.lengths?;
        let off = (1.0 / lengths - 1.0).abs();
        let longer = if lengths < 1.0 { "longer" } else { "shorter" };
        (off > LENGTH_WARNING).then(|| {
            format!(
                "Side {name} lasts {} % {longer} than the release says: check the speed or the split",
                (off * 100.0).round()
            )
        })
    }
}

/// `None` when no track was analysed nor has a release duration.
pub fn check(side: &Side) -> Option<SpeedCheck> {
    let rate = f64::from(side.rate);
    let durations = median(
        side.tracks
            .iter()
            .filter_map(|t| Some(f64::from(t.release_seconds?) * rate / (t.end - t.start) as f64)),
    );
    let tuning = median(
        (side.tracks.iter()).filter_map(|t| Some(2f64.powf(f64::from(t.tuning_cents?) / 1200.0))),
    );
    let wrong_rpm = durations.is_some_and(|d| {
        (d / RPM_RATIO - 1.0).abs() < RPM_TOLERANCE || (d * RPM_RATIO - 1.0).abs() < RPM_TOLERANCE
    });
    // Tuning wraps every semitone, ±3 %: past that only durations tell the ratio.
    let ratio = match wrong_rpm {
        true => durations,
        false => tuning.or(durations),
    }?;
    let bpms: Vec<f64> = side.tracks.iter().filter_map(|t| t.bpm).collect();
    let round_tempi = !bpms.is_empty()
        && bpms
            .iter()
            .map(|bpm| (bpm / ratio - (bpm / ratio).round()).abs())
            .sum::<f64>()
            / (bpms.len() as f64)
            < ROUND_BPM;
    let agrees =
        |estimate: Option<f64>| estimate.is_some_and(|e| (e / ratio - 1.0).abs() < AGREEMENT);
    let doubt = [
        (agrees(tuning), TUNING_CONFIDENCE),
        (agrees(durations), DURATIONS_CONFIDENCE),
        (round_tempi, TEMPO_CONFIDENCE),
    ]
    .into_iter()
    .filter(|(agrees, _)| *agrees)
    .map(|(_, confidence)| 1.0 - confidence)
    .product::<f32>();
    Some(SpeedCheck {
        ratio,
        confidence: 1.0 - doubt,
        wrong_rpm,
        lengths: durations,
    })
}

fn median(values: impl Iterator<Item = f64>) -> Option<f64> {
    let mut values: Vec<f64> = values.collect();
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied()
}
