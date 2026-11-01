//! The ports over HTTP, with ureq.

use std::collections::HashSet;
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use rip_core::ports::{Catalog, Collection};
use rip_core::{Candidate, Criteria, Release, Source};

use serde::Deserialize;
use ureq::http::Response;
use ureq::{Agent, Body};

use crate::{
    add_path, candidates_from_json, collection_from_json, encode, release_from_json, search_query,
    token_from_form,
};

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

#[derive(Deserialize)]
struct Identity {
    username: String,
}
