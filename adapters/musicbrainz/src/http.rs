//! The port over HTTP, with ureq.

use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use rip_core::ports::Catalog;
use rip_core::{Candidate, Criteria, Release, Source};
use ureq::Agent;

use crate::{candidates_from_json, query, release_from_json};

const API: &str = "https://musicbrainz.org/ws/2";

/// MusicBrainz blocks clients making more than one request a second, from anywhere in the process.
static LAST_REQUEST: Mutex<Option<Instant>> = Mutex::new(None);

pub struct MusicBrainz {
    agent: Agent,
}

impl MusicBrainz {
    pub fn new() -> Self {
        let config = Agent::config_builder()
            .user_agent("Rip/0.1 ( https://github.com/polem/rip )")
            .build();
        Self {
            agent: Agent::new_with_config(config),
        }
    }

    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<String> {
        let mut last = LAST_REQUEST.lock().unwrap();
        if let Some(wait) = last.and_then(|l| Duration::from_secs(1).checked_sub(l.elapsed())) {
            thread::sleep(wait);
        }
        *last = Some(Instant::now());
        Ok(self
            .agent
            .get(format!("{API}{path}"))
            .query_pairs(query.iter().copied())
            .query("fmt", "json")
            .call()?
            .body_mut()
            .read_to_string()?)
    }
}

impl Default for MusicBrainz {
    fn default() -> Self {
        Self::new()
    }
}

impl Catalog for MusicBrainz {
    fn source(&self) -> Source {
        Source::MusicBrainz
    }

    fn search(&self, criteria: &Criteria) -> Result<Vec<Candidate>> {
        candidates_from_json(&self.get("/release", &[("query", &query(criteria))])?)
    }

    fn release(&self, id: &str) -> Result<Release> {
        let inc = [("inc", "recordings+artist-credits+labels+media+url-rels")];
        release_from_json(&self.get(&format!("/release/{id}"), &inc)?)
    }

    fn image(&self, url: &str) -> Result<Vec<u8>> {
        Ok(self.agent.get(url).call()?.body_mut().read_to_vec()?)
    }
}
