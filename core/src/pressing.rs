//! Telling a release's pressings apart: how well each candidate matches what the album shows, its runout's
//! etchings included.

use std::cmp::Reverse;

use crate::album::{Album, Field};
use crate::photo::{self, Photo};
use crate::release::Candidate;

/// Countries as catalogues and sleeves name them: Discogs `UK`, MusicBrainz `GB`, a sleeve's `Made in England`. Codes
/// are matched only in capitals, as `IT` or `US` are words too.
const COUNTRIES: [&[&str]; 8] = [
    &["UK", "GB", "England", "Britain"],
    &["US", "USA"],
    &["DE", "Germany"],
    &["FR", "France"],
    &["NL", "Netherlands", "Holland"],
    &["IT", "Italy"],
    &["JP", "Japan"],
    &["XE", "Europe", "EU"],
];

/// The lines of a run-out groove's photo that may be etchings: matrix numbers, cutting engineers' marks.
pub fn runout(photo: &Photo) -> Vec<String> {
    (photo.lines.iter())
        .map(|l| l.text.trim().to_string())
        .filter(|l| compact(l).len() >= 3)
        .collect()
}

/// Scores each candidate on what it shares with the album's photos, its runout, and what the user typed, and sorts
/// them best first, ties left in their order. The album's other details are left out: they may be a release's
/// applied earlier, which would then always win.
pub fn rank(album: &Album, candidates: &mut [Candidate]) {
    let texts = texts(album);
    let numbers = catalogue_numbers(album);
    for candidate in candidates.iter_mut() {
        let matched: Vec<(&str, u32)> = [
            ("catalogue number", 6, catalogue_number(candidate, &numbers)),
            ("barcode", 8, barcode(&candidate.barcode, &texts)),
            (
                "runout",
                8,
                runout_matches(&candidate.runouts, &album.runout),
            ),
            ("label", 2, has_words(&texts, &candidate.label)),
            ("country", 1, country(&candidate.country, &texts)),
            (
                "year",
                1,
                has_words(&texts, candidate.year.get(..4).unwrap_or("")),
            ),
        ]
        .into_iter()
        .filter(|(_, _, matched)| *matched)
        .map(|(name, weight, _)| (name, weight))
        .collect();
        candidate.score = matched.iter().map(|(_, weight)| weight).sum();
        candidate.reason = reason(&matched.iter().map(|(name, _)| *name).collect::<Vec<_>>());
    }
    candidates.sort_by_key(|c| Reverse(c.score));
}

/// What the album shows of its pressing: its photos' lines and barcodes, their last reading, the fields typed.
fn texts(album: &Album) -> Vec<String> {
    let reading = &album.reading;
    (album.photos.iter())
        .flat_map(|p| {
            p.lines
                .iter()
                .map(|l| l.text.clone())
                .chain(p.barcodes.clone())
        })
        .chain(
            [
                &reading.catalogue_number,
                &reading.barcode,
                &reading.label,
                &reading.year,
            ]
            .map(String::clone),
        )
        .chain(album.typed.iter().map(|&f| album.field(f).to_string()))
        .collect()
}

/// The catalogue numbers the photos show, their reading's, and the one typed: neighbouring numbers of a label are
/// other releases, so each is matched whole.
fn catalogue_numbers(album: &Album) -> Vec<String> {
    let typed =
        (album.typed.contains(&Field::CatalogueNumber)).then(|| album.catalogue_number.clone());
    (photo::suggestions(&album.photos, Field::CatalogueNumber).into_iter())
        .chain([album.reading.catalogue_number.clone()])
        .chain(typed)
        .map(|n| folded(&n))
        .filter(|n| !n.is_empty())
        .collect()
}

fn catalogue_number(candidate: &Candidate, numbers: &[String]) -> bool {
    numbers.contains(&folded(&candidate.catalogue_number))
}

fn barcode(barcode: &str, texts: &[String]) -> bool {
    let barcode = digits(barcode);
    barcode.len() >= 8 && texts.iter().any(|t| digits(t) == barcode)
}

/// Whether one of the album's runout lines and one of the candidate's matrix strings hold one another, read as OCR
/// may misread them: a line is often part of an etching, the catalogue's string the whole runout.
fn runout_matches(candidate: &[String], album: &[String]) -> bool {
    candidate.iter().map(|m| folded(m)).any(|matrix| {
        (album.iter().map(|l| folded(l))).any(|line| {
            matrix.len().min(line.len()) >= 5 && (matrix.contains(&line) || line.contains(&matrix))
        })
    })
}

fn country(country: &str, texts: &[String]) -> bool {
    match (COUNTRIES.iter()).find(|names| names.iter().any(|n| n.eq_ignore_ascii_case(country))) {
        Some(names) => names.iter().any(|name| has_country(texts, name)),
        None => has_country(texts, country),
    }
}

fn has_country(texts: &[String], name: &str) -> bool {
    match name.len() {
        ..=3 => (texts.iter()).any(|t| t.split(|c: char| !c.is_alphanumeric()).any(|w| w == name)),
        _ => has_words(texts, name),
    }
}

/// Whether a text holds `phrase` as whole words, whatever their case and punctuation.
fn has_words(texts: &[String], phrase: &str) -> bool {
    let phrase = words(phrase);
    phrase.trim() != "" && texts.iter().any(|t| words(t).contains(&phrase))
}

/// `catalogue number and runout match`; empty when nothing does.
fn reason(matched: &[&str]) -> String {
    match matched {
        [] => String::new(),
        [one] => format!("{one} matches"),
        [first @ .., last] => format!("{} and {last} match", first.join(", ")),
    }
}

/// ` rca victor `: lowercase words between spaces, so that a phrase is found only whole.
fn words(text: &str) -> String {
    let words: Vec<String> = (text.split(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    format!(" {} ", words.join(" "))
}

/// Letters and digits only, uppercase: `xl-123` and `XL 123` are both `XL123`.
fn compact(text: &str) -> String {
    (text.chars().filter(|c| c.is_alphanumeric()))
        .flat_map(char::to_uppercase)
        .collect()
}

/// Compact, with the letters OCR mistakes for digits read as those digits.
fn folded(text: &str) -> String {
    (compact(text).chars())
        .map(|c| match c {
            'O' => '0',
            'I' | 'L' => '1',
            'S' => '5',
            c => c,
        })
        .collect()
}

/// The digits, without the leading zeros that make a UPC-A an EAN-13.
fn digits(text: &str) -> String {
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    digits.trim_start_matches('0').to_string()
}
