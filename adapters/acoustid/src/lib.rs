//! The `Fingerprints` port on AcoustID: Chromaprint fingerprints looked up against MusicBrainz releases.

use std::collections::HashSet;
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rip_core::ports::{FINGERPRINT_RATE, Fingerprints};
use rip_core::{Candidate, Source};
use rusty_chromaprint::{Configuration, FingerprintCompressor, Fingerprinter};
use serde_json::Value;
use ureq::Agent;

const LOOKUP: &str = "https://api.acoustid.org/v2/lookup";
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
}

impl Fingerprints for AcoustId {
    fn releases(&self, mono: &[i16], seconds: u32) -> Result<Vec<Candidate>> {
        let fingerprint = fingerprint(mono);
        let mut next = self.next.lock().unwrap();
        sleep(next.saturating_duration_since(Instant::now()));
        let response = self.agent.post(LOOKUP).send_form([
            ("client", self.client_key.as_str()),
            ("duration", &seconds.to_string()),
            ("fingerprint", &fingerprint),
            ("meta", "recordings releases tracks compress"),
            ("format", "json"),
        ]);
        *next = Instant::now() + INTERVAL;
        candidates(&response?.body_mut().read_json()?)
    }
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

fn candidates(response: &Value) -> Result<Vec<Candidate>> {
    if response["status"] != "ok" {
        bail!("AcoustID: {}", text(&response["error"]["message"]));
    }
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
    Ok(results
        .into_iter()
        .flat_map(|r| list(&r["recordings"]))
        .flat_map(|recording| list(&recording["releases"]).map(move |release| (recording, release)))
        .filter(|(_, release)| seen.insert(release["id"].clone()))
        .map(|(recording, release)| candidate(recording, release))
        .collect())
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
        }
    }

    #[test]
    fn releases_of_the_best_matches_come_first_once_each_and_weak_matches_are_dropped() {
        let response = serde_json::from_str(include_str!("../tests/lookup.json")).unwrap();

        let candidates = candidates(&response).unwrap();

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

        let error = candidates(&response).unwrap_err();

        assert!(error.to_string().contains("invalid API key"));
    }
}
