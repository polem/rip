//! The `Catalog` port over the MusicBrainz web service.

use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use rip_core::ports::Catalog;
use rip_core::{Candidate, Criteria, Release, ReleaseTrack, Source};
use serde::Deserialize;
use ureq::Agent;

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

/// The Lucene query matching every field the criteria hold.
pub fn query(criteria: &Criteria) -> String {
    let fields = [
        ("barcode", &criteria.barcode),
        ("catno", &criteria.catalogue_number),
        ("label", &criteria.label),
        ("date", &criteria.year),
        ("artist", &criteria.artist),
        ("release", &criteria.title),
    ];
    fields
        .iter()
        .filter_map(|(field, value)| {
            let value = value.as_deref()?.replace('\\', r"\\").replace('"', "\\\"");
            Some(format!("{field}:\"{value}\""))
        })
        .collect::<Vec<_>>()
        .join(" AND ")
}

#[derive(Deserialize)]
struct SearchResults {
    releases: Vec<SearchResult>,
}

#[derive(Deserialize)]
struct SearchResult {
    id: String,
    title: String,
    date: Option<String>,
    country: Option<String>,
    barcode: Option<String>,
    #[serde(rename = "artist-credit", default)]
    artist_credit: Vec<Credit>,
    #[serde(rename = "label-info", default)]
    label_info: Vec<LabelInfo>,
    #[serde(default)]
    media: Vec<Medium>,
}

#[derive(Deserialize)]
struct Credit {
    name: String,
    joinphrase: Option<String>,
}

#[derive(Deserialize)]
struct LabelInfo {
    #[serde(rename = "catalog-number")]
    catalog_number: Option<String>,
    label: Option<Label>,
}

#[derive(Deserialize)]
struct Label {
    name: String,
}

#[derive(Deserialize)]
struct Medium {
    format: Option<String>,
    #[serde(default)]
    tracks: Vec<Track>,
}

#[derive(Deserialize)]
struct Track {
    number: String,
    title: String,
    length: Option<u32>,
    #[serde(rename = "artist-credit", default)]
    artist_credit: Vec<Credit>,
    recording: Recording,
}

#[derive(Deserialize)]
struct Recording {
    id: String,
}

pub fn candidates_from_json(json: &str) -> Result<Vec<Candidate>> {
    let results: SearchResults = serde_json::from_str(json)?;
    let mut candidates: Vec<Candidate> = results
        .releases
        .into_iter()
        .map(|r| {
            let (label, catalogue_number) = first_label(r.label_info);
            Candidate {
                source: Source::MusicBrainz,
                id: r.id,
                artist: credits(&r.artist_credit),
                title: r.title,
                year: year(r.date),
                label,
                catalogue_number,
                country: r.country.unwrap_or_default(),
                format: r
                    .media
                    .into_iter()
                    .filter_map(|m| m.format)
                    .collect::<Vec<_>>()
                    .join(", "),
                thumbnail: None,
                barcode: r.barcode.unwrap_or_default(),
                runouts: Vec::new(),
                score: 0,
                reason: String::new(),
            }
        })
        .collect();
    candidates.sort_by_key(|c| !c.format.contains("Vinyl"));
    Ok(candidates)
}

#[derive(Deserialize)]
struct ReleaseJson {
    id: String,
    title: String,
    date: Option<String>,
    country: Option<String>,
    barcode: Option<String>,
    #[serde(rename = "artist-credit", default)]
    artist_credit: Vec<Credit>,
    #[serde(rename = "label-info", default)]
    label_info: Vec<LabelInfo>,
    #[serde(default)]
    media: Vec<Medium>,
    #[serde(rename = "cover-art-archive")]
    cover_art_archive: CoverArtArchive,
    #[serde(default)]
    relations: Vec<Relation>,
}

#[derive(Deserialize)]
struct CoverArtArchive {
    front: bool,
}

#[derive(Deserialize)]
struct Relation {
    url: Option<Url>,
}

#[derive(Deserialize)]
struct Url {
    resource: String,
}

pub fn release_from_json(json: &str) -> Result<Release> {
    let r: ReleaseJson = serde_json::from_str(json)?;
    let artist = credits(&r.artist_credit);
    let (label, catalogue_number) = first_label(r.label_info);
    let discs = r.media.len() as u32;
    let size = (r.media.iter())
        .find_map(|m| m.format.as_deref()?.strip_suffix(" Vinyl"))
        .unwrap_or_default()
        .to_string();
    let tracks = r
        .media
        .into_iter()
        .flat_map(|m| m.tracks)
        .map(|t| ReleaseTrack {
            artist: Some(credits(&t.artist_credit))
                .filter(|a| *a != artist)
                .unwrap_or_default(),
            position: t.number,
            title: t.title,
            seconds: t.length.map(|ms| (ms + 500) / 1000),
            musicbrainz_recording: Some(t.recording.id),
            ..ReleaseTrack::default()
        })
        .collect();
    Ok(Release {
        source: Some(Source::MusicBrainz),
        title: r.title,
        year: year(r.date),
        label,
        catalogue_number,
        barcode: r.barcode.unwrap_or_default(),
        country: r.country.unwrap_or_default(),
        discs,
        size,
        tracks,
        cover: r
            .cover_art_archive
            .front
            .then(|| format!("https://coverartarchive.org/release/{}/front", r.id)),
        discogs_id: r.relations.into_iter().find_map(|rel| {
            let id = rel
                .url?
                .resource
                .split("discogs.com/release/")
                .nth(1)?
                .to_owned();
            Some(id)
        }),
        id: r.id,
        artist,
        ..Release::default()
    })
}

fn credits(credits: &[Credit]) -> String {
    credits
        .iter()
        .map(|c| format!("{}{}", c.name, c.joinphrase.as_deref().unwrap_or_default()))
        .collect()
}

fn first_label(label_info: Vec<LabelInfo>) -> (String, String) {
    label_info
        .into_iter()
        .next()
        .map(|l| {
            (
                l.label.map(|l| l.name).unwrap_or_default(),
                l.catalog_number.unwrap_or_default(),
            )
        })
        .unwrap_or_default()
}

fn year(date: Option<String>) -> String {
    date.unwrap_or_default().chars().take(4).collect()
}
