//! The `Fingerprints` port on AcoustID: Chromaprint fingerprints looked up against MusicBrainz releases, and
//! submitted for the recordings they were identified with.

use std::collections::HashSet;
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rip_core::ports::{
    FINGERPRINT_RATE, Fingerprints, Submission, SubmissionState, SubmissionStatus,
};
use rip_core::{Candidate, Source};
use rusty_chromaprint::{Configuration, FingerprintCompressor, Fingerprinter};
use serde_json::Value;
use ureq::Agent;

const LOOKUP: &str = "https://api.acoustid.org/v2/lookup";
const SUBMIT: &str = "https://api.acoustid.org/v2/submit";
const SUBMISSION_STATUS: &str = "https://api.acoustid.org/v2/submission_status";
/// Fingerprints AcoustID takes in one submission.
const BATCH: usize = 10;
/// AcoustID asks for no more than 3 requests a second.
const INTERVAL: Duration = Duration::from_millis(334);
const MIN_SCORE: f64 = 0.5;

pub struct AcoustId {
    client_key: String,
    agent: Agent,
    next: Mutex<Instant>,
}

impl AcoustId {
    pub fn new(client_key: String) -> Self {
        Self {
            client_key,
            agent: Agent::config_builder()
                .http_status_as_error(false)
                .build()
                .into(),
            next: Mutex::new(Instant::now()),
        }
    }

    fn post(&self, url: &str, form: &[(String, String)]) -> Result<Value> {
        let mut next = self.next.lock().unwrap();
        sleep(next.saturating_duration_since(Instant::now()));
        let response =
            (self.agent.post(url)).send_form(form.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        *next = Instant::now() + INTERVAL;
        ok(response?.body_mut().read_json()?)
    }
}

impl Fingerprints for AcoustId {
    fn releases(&self, mono: &[i16], seconds: u32) -> Result<Vec<Candidate>> {
        let form = [
            ("client", self.client_key.as_str()),
            ("duration", &seconds.to_string()),
            ("fingerprint", &fingerprint(mono)),
            ("meta", "recordings releases tracks compress"),
            ("format", "json"),
        ]
        .map(|(k, v)| (k.to_string(), v.to_string()));
        Ok(candidates(&self.post(LOOKUP, &form)?))
    }

    fn submit(&self, user: &str, submissions: &[Submission]) -> Result<Vec<u64>> {
        let mut ids = Vec::new();
        for batch in submissions.chunks(BATCH) {
            let fingerprinted: Vec<_> = (batch.iter())
                .map(|s| {
                    (
                        fingerprint(&s.mono),
                        s.seconds,
                        s.musicbrainz_recording.as_str(),
                    )
                })
                .collect();
            let form = submit_form(&self.client_key, user, &fingerprinted);
            ids.extend(submission_ids(&self.post(SUBMIT, &form)?)?);
        }
        Ok(ids)
    }

    fn submission_status(&self, ids: &[u64]) -> Result<Vec<SubmissionStatus>> {
        let mut form = vec![
            ("client".to_string(), self.client_key.clone()),
            ("format".to_string(), "json".to_string()),
        ];
        form.extend(ids.iter().map(|id| ("id".to_string(), id.to_string())));
        statuses(&self.post(SUBMISSION_STATUS, &form)?)
    }
}

/// `fingerprints` as `(fingerprint, seconds, MusicBrainz recording)`, at most `BATCH`.
fn submit_form(
    client: &str,
    user: &str,
    fingerprints: &[(String, u32, &str)],
) -> Vec<(String, String)> {
    let mut form = vec![
        ("client".to_string(), client.to_string()),
        ("user".to_string(), user.to_string()),
        ("format".to_string(), "json".to_string()),
    ];
    for (n, (fingerprint, seconds, recording)) in fingerprints.iter().enumerate() {
        form.push((format!("duration.{n}"), seconds.to_string()));
        form.push((format!("fingerprint.{n}"), fingerprint.clone()));
        form.push((format!("mbid.{n}"), recording.to_string()));
    }
    form
}

fn ok(response: Value) -> Result<Value> {
    if response["status"] != "ok" {
        bail!("AcoustID: {}", text(&response["error"]["message"]));
    }
    Ok(response)
}

fn submission_ids(response: &Value) -> Result<Vec<u64>> {
    list(&response["submissions"])
        .map(|s| {
            s["id"]
                .as_u64()
                .context("AcoustID: a submission without an id")
        })
        .collect()
}

fn statuses(response: &Value) -> Result<Vec<SubmissionStatus>> {
    list(&response["submissions"])
        .map(|s| {
            Ok(SubmissionStatus {
                id: s["id"]
                    .as_u64()
                    .context("AcoustID: a submission without an id")?,
                status: match s["status"].as_str() {
                    Some("pending") => SubmissionState::Pending,
                    Some("imported") => SubmissionState::Imported,
                    _ => bail!("AcoustID: a submission of status {}", s["status"]),
                },
                acoustid: s["result"]["id"].as_str().map(str::to_string),
            })
        })
        .collect()
}

/// Chromaprint's compressed fingerprint of `mono` at `FINGERPRINT_RATE`, as `fpcalc` prints it.
pub fn fingerprint(mono: &[i16]) -> String {
    let config = Configuration::preset_test2();
    let mut printer = Fingerprinter::new(&config);
    printer
        .start(FINGERPRINT_RATE, 1)
        .expect("Chromaprint takes mono at its own rate");
    printer.consume(mono);
    printer.finish();
    URL_SAFE_NO_PAD.encode(FingerprintCompressor::from(&config).compress(printer.fingerprint()))
}

fn candidates(response: &Value) -> Vec<Candidate> {
    let mut results: Vec<&Value> = list(&response["results"])
        .filter(|r| r["score"].as_f64() >= Some(MIN_SCORE))
        .collect();
    results.sort_by(|a, b| {
        b["score"]
            .as_f64()
            .partial_cmp(&a["score"].as_f64())
            .unwrap()
    });
    let mut seen = HashSet::new();
    results
        .into_iter()
        .flat_map(|r| list(&r["recordings"]))
        .flat_map(|recording| list(&recording["releases"]).map(move |release| (recording, release)))
        .filter(|(_, release)| seen.insert(release["id"].clone()))
        .map(|(recording, release)| candidate(recording, release))
        .collect()
}

fn candidate(recording: &Value, release: &Value) -> Candidate {
    let artists = if release["artists"].is_array() {
        &release["artists"]
    } else {
        &recording["artists"]
    };
    let mut formats: Vec<&str> = Vec::new();
    for format in list(&release["mediums"]).filter_map(|m| m["format"].as_str()) {
        if !formats.contains(&format) {
            formats.push(format);
        }
    }
    Candidate {
        source: Source::MusicBrainz,
        id: text(&release["id"]),
        artist: list(artists)
            .map(|a| text(&a["name"]) + a["joinphrase"].as_str().unwrap_or(""))
            .collect(),
        title: text(&release["title"]),
        year: release["date"]["year"]
            .as_u64()
            .map(|y| y.to_string())
            .unwrap_or_default(),
        label: String::new(),
        catalogue_number: String::new(),
        country: text(&release["country"]),
        format: formats.join(", "),
        thumbnail: None,
        barcode: String::new(),
        runouts: Vec::new(),
        score: 0,
        reason: String::new(),
    }
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(
        id: &str,
        artist: &str,
        title: &str,
        year: &str,
        country: &str,
        format: &str,
    ) -> Candidate {
        Candidate {
            source: Source::MusicBrainz,
            id: id.into(),
            artist: artist.into(),
            title: title.into(),
            year: year.into(),
            label: String::new(),
            catalogue_number: String::new(),
            country: country.into(),
            format: format.into(),
            thumbnail: None,
            barcode: String::new(),
            runouts: Vec::new(),
            score: 0,
            reason: String::new(),
        }
    }

    #[test]
    fn releases_of_the_best_matches_come_first_once_each_and_weak_matches_are_dropped() {
        let response = serde_json::from_str(include_str!("../tests/lookup.json")).unwrap();

        let candidates = candidates(&response);

        assert_eq!(
            candidates,
            vec![
                candidate(
                    "e719659b-f591-4faf-ae77-f7f9ccc921c0",
                    "M83",
                    "Before the Dawn Heals Us",
                    "2014",
                    "US",
                    "12\" Vinyl, CD",
                ),
                candidate(
                    "11de51d7-32c0-4f8b-8df8-1dce7e65245f",
                    "Various Artists, François-Eudes Chanfrault",
                    "Donkey Punch",
                    "2008",
                    "GB",
                    "CD",
                ),
                candidate(
                    "4e9c3a6b-9507-450a-b513-4aa738624078",
                    "M83",
                    "Before the Dawn Heals Us",
                    "",
                    "",
                    "Digital Media",
                ),
            ]
        );
    }

    #[test]
    fn an_error_response_fails_with_its_message() {
        let response = serde_json::json!({
            "status": "error",
            "error": {"code": 4, "message": "invalid API key"}
        });

        let error = ok(response).unwrap_err();

        assert!(error.to_string().contains("invalid API key"));
    }

    #[test]
    fn a_submission_numbers_each_fingerprint_with_its_duration_and_recording() {
        let form = submit_form(
            "client-key",
            "user-key",
            &[
                (
                    "AQAAA".to_string(),
                    245,
                    "b1a9c0e9-d987-4042-ae91-78d6a3267d69",
                ),
                (
                    "AQAAB".to_string(),
                    312,
                    "6e4f2c34-6c02-4b86-a6b2-c4c3d0e0b5f1",
                ),
            ],
        );

        assert_eq!(
            form,
            [
                ("client", "client-key"),
                ("user", "user-key"),
                ("format", "json"),
                ("duration.0", "245"),
                ("fingerprint.0", "AQAAA"),
                ("mbid.0", "b1a9c0e9-d987-4042-ae91-78d6a3267d69"),
                ("duration.1", "312"),
                ("fingerprint.1", "AQAAB"),
                ("mbid.1", "6e4f2c34-6c02-4b86-a6b2-c4c3d0e0b5f1"),
            ]
            .map(|(k, v)| (k.to_string(), v.to_string()))
        );
    }

    #[test]
    fn an_imported_submission_carries_its_acoustid_and_a_pending_one_none() {
        let response = serde_json::json!({
            "status": "ok",
            "submissions": [
                {"id": 123456789, "status": "imported", "result": {"id": "9ff43b6a-4f16-427c-93c2-92307ca505e0"}},
                {"id": 123456790, "status": "pending"}
            ]
        });

        assert_eq!(
            statuses(&response).unwrap(),
            vec![
                SubmissionStatus {
                    id: 123456789,
                    status: SubmissionState::Imported,
                    acoustid: Some("9ff43b6a-4f16-427c-93c2-92307ca505e0".to_string()),
                },
                SubmissionStatus {
                    id: 123456790,
                    status: SubmissionState::Pending,
                    acoustid: None,
                },
            ]
        );
    }
}
