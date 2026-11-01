//! The `Catalog` port over the Discogs API, anonymous, with an app's consumer key, or on a user's OAuth token; the
//! `Collection` port on the user's token.

use anyhow::{Context, Result};
use rip_core::{Candidate, Criteria, Release, ReleaseTrack, Source};
use serde::Deserialize;

#[cfg(feature = "http")]
mod http;
#[cfg(feature = "http")]
pub use http::Discogs;

/// Where a release is added to the user's collection, in its Uncategorized folder.
pub fn add_path(username: &str, release: &str) -> String {
    format!(
        "/users/{}/collection/folders/1/releases/{}",
        encode(username),
        encode(release)
    )
}

/// The search's parameters. The artist and title go in the free text: the `artist` field misses an artist credited
/// under another name, `CeCe Rogers` for `Ce Ce Rogers`.
pub fn search_query(criteria: &Criteria) -> Vec<(&'static str, String)> {
    let fields = [
        ("barcode", &criteria.barcode),
        ("catno", &criteria.catalogue_number),
        ("label", &criteria.label),
        ("year", &criteria.year),
    ];
    let mut query = vec![("type", "release".to_owned())];
    query.extend(
        fields
            .iter()
            .filter_map(|(k, v)| Some((*k, v.as_deref()?.to_owned()))),
    );
    let names: Vec<&str> = [&criteria.artist, &criteria.title]
        .iter()
        .filter_map(|n| n.as_deref())
        .collect();
    if !names.is_empty() {
        query.push(("q", names.join(" ")));
    }
    query
}

/// RFC 3986 percent-encoding, as OAuth 1.0a wants its parameters.
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The token and secret of a form-encoded OAuth response.
pub fn token_from_form(body: &str) -> Result<(String, String)> {
    let field = |name: &str| {
        body.split('&')
            .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
            .map(str::to_owned)
            .with_context(|| format!("no {name} in Discogs' response: {body}"))
    };
    Ok((field("oauth_token")?, field("oauth_token_secret")?))
}

#[derive(Deserialize)]
struct SearchResults {
    results: Vec<SearchResult>,
}

#[derive(Deserialize)]
struct SearchResult {
    id: u64,
    title: String,
    thumb: Option<String>,
    year: Option<String>,
    country: Option<String>,
    catno: Option<String>,
    #[serde(default)]
    label: Vec<String>,
    #[serde(default)]
    format: Vec<String>,
}

pub fn candidates_from_json(json: &str) -> Result<Vec<Candidate>> {
    let results: SearchResults = serde_json::from_str(json)?;
    let mut candidates: Vec<Candidate> = results
        .results
        .into_iter()
        .map(|r| {
            let (artist, title) = r.title.split_once(" - ").unwrap_or(("", &r.title));
            Candidate {
                source: Source::Discogs,
                id: r.id.to_string(),
                artist: strip_number(artist).to_owned(),
                title: title.to_owned(),
                year: r.year.unwrap_or_default(),
                label: r.label.into_iter().next().unwrap_or_default(),
                catalogue_number: r.catno.unwrap_or_default(),
                country: r.country.unwrap_or_default(),
                format: r.format.join(", "),
                thumbnail: r.thumb.filter(|t| !t.is_empty()),
                barcode: String::new(),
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
struct CollectionPage {
    pagination: Pagination,
    releases: Vec<CollectionRelease>,
}

#[derive(Deserialize)]
struct Pagination {
    pages: u32,
}

#[derive(Deserialize)]
struct CollectionRelease {
    basic_information: BasicInformation,
}

#[derive(Deserialize)]
struct BasicInformation {
    id: u64,
    title: String,
    year: Option<u32>,
    thumb: Option<String>,
    #[serde(default)]
    artists: Vec<Artist>,
    #[serde(default)]
    labels: Vec<Label>,
    #[serde(default)]
    formats: Vec<Format>,
}

/// A page of the user's collection, and how many pages it has.
pub fn collection_from_json(json: &str) -> Result<(Vec<Candidate>, u32)> {
    let page: CollectionPage = serde_json::from_str(json)?;
    let releases = (page.releases.into_iter())
        .map(|r| r.basic_information)
        .map(|r| {
            let label = r.labels.into_iter().next();
            Candidate {
                source: Source::Discogs,
                id: r.id.to_string(),
                artist: artists(&r.artists),
                title: r.title,
                year: (r.year.filter(|&y| y > 0))
                    .map(|y| y.to_string())
                    .unwrap_or_default(),
                label: label.as_ref().map(|l| l.name.clone()).unwrap_or_default(),
                catalogue_number: label.map(|l| l.catno).unwrap_or_default(),
                country: String::new(),
                format: (r.formats.into_iter())
                    .flat_map(|f| std::iter::once(f.name).chain(f.descriptions))
                    .collect::<Vec<_>>()
                    .join(", "),
                thumbnail: r.thumb.filter(|t| !t.is_empty()),
                barcode: String::new(),
                runouts: Vec::new(),
                score: 0,
                reason: String::new(),
            }
        })
        .collect();
    Ok((releases, page.pagination.pages))
}

#[derive(Deserialize)]
struct ReleaseJson {
    id: u64,
    title: String,
    year: Option<u32>,
    country: Option<String>,
    #[serde(default)]
    artists: Vec<Artist>,
    #[serde(default)]
    labels: Vec<Label>,
    #[serde(default)]
    identifiers: Vec<Identifier>,
    #[serde(default)]
    formats: Vec<Format>,
    #[serde(default)]
    images: Vec<Image>,
    #[serde(default)]
    tracklist: Vec<Track>,
}

#[derive(Deserialize)]
struct Artist {
    name: String,
    #[serde(default)]
    anv: String,
    #[serde(default)]
    join: String,
}

#[derive(Deserialize)]
struct Label {
    name: String,
    catno: String,
}

#[derive(Deserialize)]
struct Identifier {
    #[serde(rename = "type")]
    kind: String,
    value: String,
}

#[derive(Deserialize)]
struct Format {
    name: String,
    qty: String,
    #[serde(default)]
    descriptions: Vec<String>,
}

#[derive(Deserialize)]
struct Image {
    #[serde(rename = "type")]
    kind: String,
    uri: String,
}

#[derive(Deserialize)]
struct Track {
    position: String,
    type_: String,
    title: String,
    #[serde(default)]
    duration: String,
    #[serde(default)]
    artists: Vec<Artist>,
}

pub fn release_from_json(json: &str) -> Result<Release> {
    let r: ReleaseJson = serde_json::from_str(json)?;
    let artist = artists(&r.artists);
    let label = r.labels.into_iter().next();
    let vinyls: u32 = r
        .formats
        .iter()
        .filter(|f| f.name == "Vinyl")
        .map(|f| f.qty.parse::<u32>())
        .sum::<Result<_, _>>()?;
    let size = (r.formats.iter())
        .filter(|f| f.name == "Vinyl")
        .flat_map(|f| &f.descriptions)
        .find(|d| ["7\"", "10\"", "12\""].contains(&d.as_str()))
        .cloned()
        .unwrap_or_default();
    let tracks = r
        .tracklist
        .into_iter()
        .filter(|t| t.type_ == "track")
        .map(|t| ReleaseTrack {
            artist: Some(artists(&t.artists))
                .filter(|a| *a != artist)
                .unwrap_or_default(),
            position: t.position,
            title: t.title,
            seconds: seconds(&t.duration),
            ..ReleaseTrack::default()
        })
        .collect();
    Ok(Release {
        source: Some(Source::Discogs),
        id: r.id.to_string(),
        title: r.title,
        year: r
            .year
            .filter(|&y| y > 0)
            .map(|y| y.to_string())
            .unwrap_or_default(),
        label: label.as_ref().map(|l| l.name.clone()).unwrap_or_default(),
        catalogue_number: label.map(|l| l.catno).unwrap_or_default(),
        barcode: (r.identifiers.iter())
            .find(|i| i.kind == "Barcode")
            .map(|i| i.value.clone())
            .unwrap_or_default(),
        runouts: (r.identifiers.into_iter())
            .filter(|i| i.kind == "Matrix / Runout")
            .map(|i| i.value)
            .collect(),
        country: r.country.unwrap_or_default(),
        discs: vinyls.max(1),
        size,
        tracks,
        cover: r
            .images
            .into_iter()
            .find(|i| i.kind == "primary")
            .map(|i| i.uri),
        artist,
        ..Release::default()
    })
}

fn artists(artists: &[Artist]) -> String {
    let mut joined = String::new();
    for (i, a) in artists.iter().enumerate() {
        joined += strip_number(if a.anv.is_empty() { &a.name } else { &a.anv });
        if i + 1 < artists.len() {
            match a.join.trim() {
                "" | "," => joined += ", ",
                join => joined += &format!(" {join} "),
            }
        }
    }
    joined
}

/// Drops the ` (2)` Discogs appends to tell apart artists sharing a name.
fn strip_number(name: &str) -> &str {
    name.strip_suffix(')')
        .and_then(|n| n.rsplit_once(" ("))
        .filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .map_or(name, |(name, _)| name)
}

fn seconds(duration: &str) -> Option<u32> {
    duration
        .split(':')
        .map(|part| part.parse::<u32>().ok())
        .try_fold(0, |total, part| Some(total * 60 + part?))
}
