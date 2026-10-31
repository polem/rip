//! The `Catalog` port over the Discogs API, anonymous, with an app's consumer key, or on a user's OAuth token; the
//! `Collection` port on the user's token.

use std::collections::HashSet;
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use rip_core::ports::{Catalog, Collection};
use rip_core::{Candidate, Criteria, Release, ReleaseTrack, Source};
use serde::Deserialize;
use ureq::http::Response;
use ureq::{Agent, Body};

const API: &str = "https://api.discogs.com";
/// Requests a minute a collection's pages leave to the user's searches: Discogs allows 60 on a user's token.
const LEFT_TO_SEARCHES: u32 = 20;

pub struct Discogs {
    agent: Agent,
    consumer: Option<(String, String)>,
    token: Mutex<Option<(String, String)>>,
    /// The token's user, once asked.
    username: Mutex<Option<String>>,
}

impl Discogs {
    pub fn anonymous() -> Self {
        Self::new(None)
    }

    pub fn with_consumer(key: &str, secret: &str) -> Self {
        Self::new(Some((key.to_owned(), secret.to_owned())))
    }

    fn new(consumer: Option<(String, String)>) -> Self {
        let config = Agent::config_builder()
            .user_agent("Rip/0.1 +https://github.com/polem/rip")
            .build();
        Self {
            agent: Agent::new_with_config(config),
            consumer,
            token: Mutex::new(None),
            username: Mutex::new(None),
        }
    }

    /// The user's OAuth access token and secret; `None` falls back to the consumer key alone.
    pub fn set_token(&self, token: Option<(String, String)>) {
        *self.token.lock().unwrap() = token;
        *self.username.lock().unwrap() = None;
    }

    /// Starts the OAuth flow: the request token, its secret, and the page where the user authorises it.
    pub fn request_token(&self, callback: &str) -> Result<(String, String, String)> {
        let header = self.oauth(None, Some(("oauth_callback", callback)))?;
        let body = self
            .agent
            .get(format!("{API}/oauth/request_token"))
            .header("Authorization", header)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .call()?
            .body_mut()
            .read_to_string()?;
        let (token, secret) = token_from_form(&body)?;
        let url = format!("https://www.discogs.com/oauth/authorize?oauth_token={token}");
        Ok((token, secret, url))
    }

    /// Ends the OAuth flow with the verifier the callback received: the access token and its secret.
    pub fn access_token(
        &self,
        request_token: &str,
        request_secret: &str,
        verifier: &str,
    ) -> Result<(String, String)> {
        let header = self.oauth(
            Some((request_token, request_secret)),
            Some(("oauth_verifier", verifier)),
        )?;
        let body = self
            .agent
            .post(format!("{API}/oauth/access_token"))
            .header("Authorization", header)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .send_empty()?
            .body_mut()
            .read_to_string()?;
        token_from_form(&body)
    }

    fn oauth(&self, token: Option<(&str, &str)>, extra: Option<(&str, &str)>) -> Result<String> {
        let (key, secret) = self.consumer.as_ref().context("no Discogs consumer key")?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
        let (token, token_secret) = token.unwrap_or_default();
        let mut params = vec![
            ("oauth_consumer_key", key.as_str()),
            ("oauth_signature_method", "PLAINTEXT"),
            ("oauth_version", "1.0"),
        ];
        let nonce = now.as_nanos().to_string();
        let timestamp = now.as_secs().to_string();
        let signature = format!("{}&{}", encode(secret), encode(token_secret));
        params.extend([
            ("oauth_nonce", nonce.as_str()),
            ("oauth_timestamp", timestamp.as_str()),
            ("oauth_signature", signature.as_str()),
        ]);
        params.extend(extra);
        if !token.is_empty() {
            params.push(("oauth_token", token));
        }
        let fields: Vec<String> = params
            .iter()
            .map(|(k, v)| format!("{k}=\"{}\"", encode(v)))
            .collect();
        Ok(format!("OAuth {}", fields.join(", ")))
    }

    fn authorization(&self) -> Result<Option<String>> {
        let token = self.token.lock().unwrap().clone();
        Ok(match (&self.consumer, token) {
            (Some(_), Some((token, secret))) => Some(self.oauth(Some((&token, &secret)), None)?),
            (Some((key, secret)), None) => Some(format!("Discogs key={key}, secret={secret}")),
            (None, _) => None,
        })
    }

    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<String> {
        Ok(self.call(path, query)?.body_mut().read_to_string()?)
    }

    fn call(&self, path: &str, query: &[(&str, &str)]) -> Result<Response<Body>> {
        let mut request = self
            .agent
            .get(format!("{API}{path}"))
            .query_pairs(query.iter().copied());
        if let Some(authorization) = self.authorization()? {
            request = request.header("Authorization", authorization);
        }
        Ok(request.call()?)
    }

    fn username(&self) -> Result<String> {
        if let Some(username) = self.username.lock().unwrap().clone() {
            return Ok(username);
        }
        ensure!(
            self.token.lock().unwrap().is_some(),
            "not connected to Discogs"
        );
        let identity: Identity = serde_json::from_str(&self.get("/oauth/identity", &[])?)?;
        *self.username.lock().unwrap() = Some(identity.username.clone());
        Ok(identity.username)
    }
}

impl Collection for Discogs {
    fn releases(&self) -> Result<Vec<Candidate>> {
        let path = format!(
            "/users/{}/collection/folders/0/releases",
            encode(&self.username()?)
        );
        let mut releases = Vec::new();
        for page in 1.. {
            let number = page.to_string();
            let query = [
                ("per_page", "100"),
                ("page", &number),
                ("sort", "added"),
                ("sort_order", "desc"),
            ];
            let mut response = self.call(&path, &query)?;
            let remaining = (response.headers().get("X-Discogs-Ratelimit-Remaining"))
                .and_then(|r| r.to_str().ok()?.parse::<u32>().ok());
            let (found, pages) = collection_from_json(&response.body_mut().read_to_string()?)?;
            releases.extend(found);
            if page >= pages {
                break;
            }
            if remaining.is_some_and(|r| r < LEFT_TO_SEARCHES) {
                sleep(Duration::from_secs(2));
            }
        }
        let mut seen = HashSet::new();
        releases.retain(|r| seen.insert(r.id.clone()));
        Ok(releases)
    }

    fn add(&self, release: &str) -> Result<()> {
        let path = add_path(&self.username()?, release);
        let authorization = self.authorization()?.context("no Discogs consumer key")?;
        self.agent
            .post(format!("{API}{path}"))
            .header("Authorization", authorization)
            .send_empty()?;
        Ok(())
    }
}

/// Where a release is added to the user's collection, in its Uncategorized folder.
pub fn add_path(username: &str, release: &str) -> String {
    format!(
        "/users/{}/collection/folders/1/releases/{}",
        encode(username),
        encode(release)
    )
}

impl Catalog for Discogs {
    fn source(&self) -> Source {
        Source::Discogs
    }

    fn search(&self, criteria: &Criteria) -> Result<Vec<Candidate>> {
        let query = search_query(criteria);
        let query: Vec<_> = query.iter().map(|(k, v)| (*k, v.as_str())).collect();
        candidates_from_json(&self.get("/database/search", &query)?)
    }

    fn release(&self, id: &str) -> Result<Release> {
        release_from_json(&self.get(&format!("/releases/{id}"), &[])?)
    }

    fn image(&self, url: &str) -> Result<Vec<u8>> {
        Ok(self.agent.get(url).call()?.body_mut().read_to_vec()?)
    }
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
struct Identity {
    username: String,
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
