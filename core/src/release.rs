//! Releases as catalogues know them, and what a search for one goes by.

use serde::{Deserialize, Serialize};

use std::collections::HashSet;

use crate::album::Field;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Discogs,
    MusicBrainz,
}

/// What a search goes by, read off a sleeve's photos or typed: any of it may be missing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Criteria {
    pub barcode: Option<String>,
    pub catalogue_number: Option<String>,
    pub label: Option<String>,
    pub year: Option<String>,
    pub artist: Option<String>,
    pub title: Option<String>,
}

/// A release a search found, or the user's collection holds, before it is fetched whole.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub source: Source,
    /// The catalogue's own id.
    pub id: String,
    pub artist: String,
    pub title: String,
    pub year: String,
    pub label: String,
    pub catalogue_number: String,
    pub country: String,
    /// As the catalogue words it, e.g. `Vinyl, 12", 33 ⅓ RPM`.
    pub format: String,
    pub thumbnail: Option<String>,
    /// Empty until known: Discogs' searches leave it out, its releases have it.
    pub barcode: String,
    /// The matrix and runout etchings the catalogue lists, once its release is fetched.
    pub runouts: Vec<String>,
    /// How well it matches the album, as `pressing::rank` scores it: 0 until ranked.
    pub score: u32,
    /// What it shares with the album: `catalogue number and runout match`.
    pub reason: String,
}

/// A pressing, whole.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Release {
    pub source: Option<Source>,
    pub id: String,
    pub artist: String,
    pub title: String,
    pub year: String,
    pub label: String,
    pub catalogue_number: String,
    pub barcode: String,
    /// The matrix and runout etchings.
    pub runouts: Vec<String>,
    pub country: String,
    /// Discs in the set: two for a double album.
    pub discs: u32,
    /// The discs' diameter as printed: `7"`, `10"`, `12"`; empty when unknown.
    pub size: String,
    pub tracks: Vec<ReleaseTrack>,
    pub cover: Option<String>,
    /// The other catalogue's id, when one links to the other.
    pub discogs_id: Option<String>,
    pub musicbrainz_id: Option<String>,
}

impl Release {
    pub fn field(&self, field: Field) -> &str {
        match field {
            Field::Artist => &self.artist,
            Field::Title => &self.title,
            Field::Year => &self.year,
            Field::Label => &self.label,
            Field::CatalogueNumber => &self.catalogue_number,
            Field::Barcode => &self.barcode,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReleaseTrack {
    /// As printed: `A1`, `B`, `C2`…
    pub position: String,
    pub title: String,
    /// Empty when it is the release's.
    pub artist: String,
    pub seconds: Option<u32>,
    pub musicbrainz_recording: Option<String>,
    /// Empty when it is the release's, as are its producer.
    pub remixer: String,
    pub producer: String,
}

/// The vinyl releases of the user's collection whose id is not among the albums' Discogs releases, `ripped`, in
/// the collection's order.
pub fn not_ripped(collection: &[Candidate], ripped: &[String]) -> Vec<Candidate> {
    let ripped: HashSet<&String> = ripped.iter().collect();
    (collection.iter())
        .filter(|c| c.format.contains("Vinyl") && !ripped.contains(&c.id))
        .cloned()
        .collect()
}
