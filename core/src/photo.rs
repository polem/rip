//! What a sleeve's and its labels' photos tell of their release, read off the text and barcodes recognised in them.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::album::Field;
use crate::names;
use crate::release::{Criteria, ReleaseTrack};

/// Words printed beside numbers on sleeves and labels that are no catalogue number's prefix.
const NOT_PREFIXES: [&str; 18] = [
    "SIDE", "LC", "LP", "EP", "CD", "RPM", "STEREO", "MONO", "CAT", "NO", "VOL", "DISC", "TRACK",
    "PART", "ISBN", "ISRC", "UPC", "EAN",
];
/// Words naming a side before its letter or number: `Face A`, `Seite 2`.
const SIDE_WORDS: [&str; 4] = ["side", "face", "seite", "lado"];
/// What a label prints beside its titles: credits, publishing, pressing.
const CREDITS: [&str; 22] = [
    "produced",
    "producer",
    "prod.",
    "remixed by",
    "mixed by",
    "written",
    "arranged",
    "engineer",
    "published",
    "publishing",
    "licensed",
    "license",
    "licence",
    "distributed",
    "manufactured",
    "made in",
    "recorded",
    "rights",
    "unauthori",
    "copyright",
    "courtesy",
    "mastered",
];
/// The most suggestions a field gets from the photos.
pub(crate) const SUGGESTIONS: usize = 8;

/// A photo's recognised text, line by line in reading order, and the barcodes decoded in it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Photo {
    pub lines: Vec<Line>,
    pub barcodes: Vec<String>,
    pub kind: PhotoKind,
    /// Its JPEG in the album's folder.
    pub file: Option<String>,
    /// A label's JPEG cropped to the label and straightened round, beside `file`.
    pub crop: Option<String>,
}

/// What a photo shows of the record.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhotoKind {
    Front,
    Back,
    /// `side` is its side's letter, when known.
    Label {
        side: Option<String>,
    },
    /// The text etched in the run-out groove.
    Runout,
    #[default]
    Other,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    pub text: String,
    /// Its bounding box's height, relative to the photo's.
    pub height: f32,
}

/// What the photos show of their release, as the heuristics here or a host's language model read it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reading {
    pub artist: String,
    pub title: String,
    pub year: String,
    pub label: String,
    pub catalogue_number: String,
    pub barcode: String,
    pub tracks: Vec<ReleaseTrack>,
    pub remixer: String,
    pub producer: String,
    /// As printed: `℗ 1997 Strictly Records Ltd.`.
    pub copyright: String,
    /// The artist and title a language model would search the release by, when it read the photos.
    pub search_artist: String,
    pub search_title: String,
}

impl Reading {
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

    pub fn field_mut(&mut self, field: Field) -> &mut String {
        match field {
            Field::Artist => &mut self.artist,
            Field::Title => &mut self.title,
            Field::Year => &mut self.year,
            Field::Label => &mut self.label,
            Field::CatalogueNumber => &mut self.catalogue_number,
            Field::Barcode => &mut self.barcode,
        }
    }
}

/// The release as far as the photos show it: the two biggest names as artist and title, the one printed first
/// being the artist, and the longest tracklist one of them lists.
pub fn read(photos: &[Photo]) -> Reading {
    let found = criteria(photos);
    let mut names = names(photos);
    names.truncate(2);
    names.sort_by_key(|(order, _)| *order);
    let mut names = names.into_iter().map(|(_, name)| name);
    let texts = texts(photos);
    let (remixer, producer, copyright) = names::credits(&lines(&texts).collect::<Vec<_>>());
    let artist = names.next().unwrap_or_default();
    Reading {
        tracks: tracks(photos, &artist),
        artist,
        title: names.next().unwrap_or_default(),
        year: found.year.unwrap_or_default(),
        label: found.label.unwrap_or_default(),
        catalogue_number: found.catalogue_number.unwrap_or_default(),
        barcode: found.barcode.unwrap_or_default(),
        remixer,
        producer,
        copyright,
        ..Reading::default()
    }
}

/// What a photo likely shows, from its text and the shapes the host found in it: a square sleeve, a round label.
pub fn guess_kind(photo: &Photo, square: bool, round: bool) -> PhotoKind {
    let lines = &photo.lines;
    // A back sleeve's text is dense, and its barcode printed there.
    let back = lines.len() >= 12 || !photo.barcodes.is_empty();
    if square || back {
        return match back || tracklist(lines).len() >= 3 {
            true => PhotoKind::Back,
            false => PhotoKind::Front,
        };
    }
    let side = label_side(lines);
    let speed = (lines.iter().flat_map(|l| l.text.split_whitespace()))
        .any(|t| trim(t).eq_ignore_ascii_case("RPM"));
    if round || side.is_some() || speed {
        return PhotoKind::Label {
            side: side.map(String::from),
        };
    }
    if tracklist(lines).len() >= 3 {
        return PhotoKind::Back;
    }
    let etched = |text: &str| {
        text.len() <= 30
            && text.chars().any(|c| c.is_ascii_digit())
            && !text.chars().any(char::is_lowercase)
    };
    if (1..=4).contains(&lines.len()) && lines.iter().all(|l| etched(l.text.trim())) {
        return PhotoKind::Runout;
    }
    let biggest = lines.iter().map(|l| l.height).fold(0.0, f32::max);
    if biggest >= 0.06 && lines.len() <= 8 {
        return PhotoKind::Front;
    }
    PhotoKind::Other
}

/// The lines etched in the run-out grooves the photos show.
pub fn runout(photos: &[Photo]) -> Vec<String> {
    (photos.iter().filter(|p| p.kind == PhotoKind::Runout))
        .flat_map(|p| &p.lines)
        .map(|l| l.text.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// The photos of printed text: not of a run-out groove's etching.
pub(crate) fn printed(photos: &[Photo]) -> impl Iterator<Item = &Photo> {
    photos.iter().filter(|p| p.kind != PhotoKind::Runout)
}

/// The side a label names anywhere on it.
fn label_side(lines: &[Line]) -> Option<char> {
    lines.iter().find_map(|l| side_header(l.text.trim()))
}

/// The side a photo shows, when it is a label's and the user or its text names it.
fn photo_side(photo: &Photo) -> Option<char> {
    match &photo.kind {
        PhotoKind::Label { side: Some(side) } => side.chars().next(),
        PhotoKind::Label { side: None } => label_side(&photo.lines),
        _ => None,
    }
}

/// Each side's longest tracklist among the photos', a label's bare numbers being on its side, then the tracks listed
/// on no side that no side lists. A photo listing titles without positions loses those another side lists.
fn tracks(photos: &[Photo], artist: &str) -> Vec<ReleaseTrack> {
    let mut sides: BTreeMap<Option<char>, (bool, Vec<ReleaseTrack>)> = BTreeMap::new();
    for photo in printed(photos).filter(|p| p.kind != PhotoKind::Front) {
        let mut listed = sided_tracklist(&photo.lines, photo_side(photo));
        let titled = listed.is_empty();
        if titled {
            listed = titles(photo, artist);
        }
        let mut found: BTreeMap<Option<char>, Vec<ReleaseTrack>> = BTreeMap::new();
        for (at, track) in listed {
            found.entry(at).or_default().push(track);
        }
        for (at, tracks) in found {
            let longest = sides.entry(at).or_default();
            if tracks.len() > longest.1.len() {
                *longest = (titled, tracks);
            }
        }
    }
    let listed: Vec<(char, String)> = (sides.iter())
        .filter_map(|(at, (_, tracks))| Some((at.as_ref()?, tracks)))
        .flat_map(|(at, tracks)| tracks.iter().map(|t| (*at, t.title.to_lowercase())))
        .collect();
    for (at, (titled, tracks)) in &mut sides {
        if !*titled {
            continue;
        }
        tracks.retain(|t| {
            let title = t.title.to_lowercase();
            !listed
                .iter()
                .any(|(side, other)| Some(*side) != *at && *other == title)
        });
        if let Some(side) = at {
            for (n, track) in tracks.iter_mut().enumerate() {
                track.position = format!("{side}{}", n + 1);
            }
        }
    }
    let unsided = sides.remove(&None).unwrap_or_default().1;
    let mut tracks: Vec<ReleaseTrack> = sides.into_values().flat_map(|(_, t)| t).collect();
    let rest: Vec<ReleaseTrack> = (unsided.into_iter())
        .filter(|t| {
            !tracks
                .iter()
                .any(|s| s.title.eq_ignore_ascii_case(&t.title))
        })
        .collect();
    tracks.extend(rest);
    tracks
}

/// The sides whose label lists titles without positions nor another side's marker: whether it lists the whole record
/// is for its recorded sides' track counts to tell.
pub fn unmarked_sides(photos: &[Photo]) -> Vec<String> {
    (printed(photos).filter(|p| matches!(p.kind, PhotoKind::Label { .. })))
        .filter(|p| sided_tracklist(&p.lines, photo_side(p)).is_empty())
        .filter_map(|p| {
            let titles = titles(p, "");
            let side = titles.first()?.0?;
            (titles.iter().all(|(s, _)| *s == Some(side))).then(|| side.to_string())
        })
        .collect()
}

/// The titles a photo lists without positions, each with its side: on a label of a known side its title lines, on a
/// back sleeve its lines ending in a length, a marker naming the side of those after it. A line holding only a version
/// is the title above's in that version: its subtitle when bracketed under a bare title, else a track of its own
/// (`Dub` under `You Can't Hide` on a 12").
fn titles(photo: &Photo, artist: &str) -> Vec<(Option<char>, ReleaseTrack)> {
    let on_label = matches!(photo.kind, PhotoKind::Label { .. });
    let marker = |text: &str| side_header(text).or_else(|| on_label.then(|| bare_side(text))?);
    let mut side =
        photo_side(photo).or_else(|| photo.lines.iter().find_map(|l| marker(l.text.trim())));
    if (on_label && side.is_none()) || (!on_label && photo.kind != PhotoKind::Back) {
        return Vec::new();
    }
    let credits: Vec<String> = (photo.lines.iter())
        .map(|l| l.text.to_lowercase())
        .filter(|l| {
            l.contains(['℗', '©']) || l.contains("(p)") || l.contains("(c)") || label(l).is_some()
        })
        .collect();
    let mut tracks: Vec<(Option<char>, ReleaseTrack)> = Vec::new();
    for line in &photo.lines {
        let text = line.text.trim();
        if let Some(letter) = marker(text) {
            side = Some(letter);
            continue;
        }
        let (title, seconds) = duration(text);
        if !on_label && seconds.is_none() {
            continue;
        }
        if names::is_version_only(&title) {
            let Some((_, above)) = tracks.last_mut() else {
                continue;
            };
            let base = base_title(&above.title).to_string();
            let titled = format!(
                "{base} ({})",
                title.trim_matches(['(', ')', '[', ']']).trim()
            );
            if title.starts_with(['(', '[']) && base == above.title {
                above.title = titled;
                above.seconds = above.seconds.or(seconds);
            } else {
                tracks.push((side, track(titled, seconds)));
            }
        } else if is_title(&title, &credits, artist) {
            tracks.push((side, track(title, seconds)));
        }
    }
    tracks
}

fn track(title: String, seconds: Option<u32>) -> ReleaseTrack {
    ReleaseTrack {
        title,
        seconds,
        ..ReleaseTrack::default()
    }
}

/// A title as printed, not the label's name found in its `credits`, the `artist`, a credit, a code, a year, a speed nor
/// a format.
fn is_title(text: &str, credits: &[String], artist: &str) -> bool {
    let lower = text.to_lowercase();
    let tokens: Vec<&str> = text.split_whitespace().map(trim).collect();
    let printed = |t: &&str| {
        t.chars().any(|c| c.is_ascii_digit()) || NOT_PREFIXES.contains(&t.to_uppercase().as_str())
    };
    text.chars().filter(|c| c.is_alphabetic()).count() >= 2
        && !CREDITS.iter().any(|c| lower.contains(c))
        && !tokens.iter().all(printed)
        && (0..tokens.len()).all(|i| {
            tokens[i].chars().filter(char::is_ascii_digit).count() < 3
                && code_at(&tokens[i..]).is_none()
        })
        && !lower.eq_ignore_ascii_case(artist)
        && !credits.iter().any(|c| c.contains(&lower))
}

/// The title without the versions ending it: `You Can't Hide` in `You Can't Hide (Vocal Mix)`.
fn base_title(title: &str) -> &str {
    let mut base = title.trim();
    while let Some((before, _)) =
        (base.strip_suffix([')', ']'])).and_then(|b| b.rsplit_once(['(', '[']))
    {
        base = before.trim_end();
    }
    (base.rsplit_once(" - "))
        .filter(|(_, version)| names::is_version_only(version))
        .map_or(base, |(before, _)| before.trim_end())
}

/// What is plainly printed: the catalogue number after `Cat. No.` first, then one on a label's photo, then the
/// first found; the year after ℗ or © first; the scanned barcode first.
pub fn criteria(photos: &[Photo]) -> Criteria {
    let texts = texts(photos);
    Criteria {
        barcode: barcodes(photos).into_iter().next(),
        catalogue_number: codes(&texts)
            .min_by_key(|(score, _)| Reverse(*score))
            .map(|(_, code)| code),
        label: lines(&texts).find_map(label),
        year: years(&texts)
            .min_by_key(|(marked, _)| !marked)
            .map(|(_, year)| year),
        ..Criteria::default()
    }
}

/// What the photos show that could fill `field`, likeliest first.
pub fn suggestions(photos: &[Photo], field: Field) -> Vec<String> {
    let texts = texts(photos);
    let names = || names(photos).into_iter().map(|(_, name)| name);
    let found: Vec<String> = match field {
        Field::Artist | Field::Title => names().collect(),
        Field::Label => lines(&texts).filter_map(label).chain(names()).collect(),
        Field::Year => years(&texts).map(|(_, year)| year).collect(),
        Field::CatalogueNumber => codes(&texts).map(|(_, code)| code).collect(),
        Field::Barcode => barcodes(photos),
    };
    let mut unique = Vec::new();
    for found in found {
        if unique.len() < SUGGESTIONS && !unique.contains(&found) {
            unique.push(found);
        }
    }
    unique
}

/// One text per photo, its lines joined.
fn texts(photos: &[Photo]) -> Vec<String> {
    printed(photos)
        .map(|p| {
            (p.lines.iter().map(|l| l.text.as_str()))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .collect()
}

fn lines(texts: &[String]) -> impl Iterator<Item = &str> {
    texts.iter().flat_map(|t| t.lines())
}

/// The scanned ones first, then those printed under their bars.
fn barcodes(photos: &[Photo]) -> Vec<String> {
    let scanned = (printed(photos).flat_map(|p| &p.barcodes))
        .map(|b| b.trim())
        .filter(|b| b.bytes().all(|c| c.is_ascii_digit()) && is_ean(b))
        .map(str::to_string);
    let under_bars = (printed(photos).flat_map(|p| &p.lines)).filter_map(|l| barcode(&l.text));
    scanned.chain(under_bars).collect()
}

/// The lines that may name the artist, the title or the label, biggest first, each with its rank in reading order
/// across the photos.
fn names(photos: &[Photo]) -> Vec<(usize, String)> {
    let mut lines: Vec<(usize, &Line)> = (printed(photos).flat_map(|p| &p.lines))
        .enumerate()
        .filter(|(_, l)| is_name(l.text.trim()))
        .collect();
    lines.sort_by(|(_, a), (_, b)| b.height.total_cmp(&a.height));
    let mut names: Vec<(usize, String)> = Vec::new();
    for (order, line) in lines {
        let name = line.text.trim();
        if !names.iter().any(|(_, n)| n.eq_ignore_ascii_case(name)) {
            names.push((order, name.to_string()));
        }
    }
    names
}

/// Words, not a side, a track, a code, a year nor a format.
fn is_name(line: &str) -> bool {
    let tokens: Vec<&str> = line.split_whitespace().map(trim).collect();
    line.chars().filter(|c| c.is_alphabetic()).count() >= 2
        && side_header(line).is_none()
        && position(line, None).is_none()
        && (0..tokens.len()).all(|i| {
            as_year(tokens[i]).is_none()
                && !NOT_PREFIXES.contains(&tokens[i].to_uppercase().as_str())
                && code_at(&tokens[i..]).is_none()
        })
}

/// The label a line credits: `Strictly Records` in `℗ 1994 Strictly Records Ltd.`.
fn label(line: &str) -> Option<String> {
    let tokens: Vec<&str> = line.split_whitespace().map(trim).collect();
    let end = (tokens.iter())
        .position(|t| t.eq_ignore_ascii_case("records") || t.eq_ignore_ascii_case("recordings"))?;
    let start = (0..end)
        .rev()
        .take_while(|&i| tokens[i].starts_with(char::is_uppercase))
        .last()?;
    Some(tokens[start..=end].join(" "))
}

/// The tracks a sleeve or label lists, in order: `A1 Title 5:32`, `A1. Title`, `B2 - Title (4:10)`, or numbered
/// under a `Side A`. A line is a track only when its position follows the last one's, so stray numbers are not.
pub fn tracklist(lines: &[Line]) -> Vec<ReleaseTrack> {
    (sided_tracklist(lines, None).into_iter())
        .map(|(_, track)| track)
        .collect()
}

/// The tracks listed, each with its side, bare numbers being on `side` until a header names another.
fn sided_tracklist(lines: &[Line], mut side: Option<char>) -> Vec<(Option<char>, ReleaseTrack)> {
    let mut tracks = Vec::new();
    let mut last = None;
    for line in lines {
        let text = line.text.trim();
        if let Some(letter) = side_header(text) {
            side = Some(letter);
            continue;
        }
        let Some((printed, at, rest)) = position(text, side) else {
            continue;
        };
        let (title, seconds) = duration(rest);
        if !follows(last, at) || !title.chars().any(char::is_alphabetic) {
            continue;
        }
        last = Some(at);
        let track = ReleaseTrack {
            position: printed,
            title,
            seconds,
            ..ReleaseTrack::default()
        };
        tracks.push((at.0, track));
    }
    tracks
}

/// A side and a number on it, either missing.
type At = (Option<char>, Option<u32>);

/// The record's first track, the next side's first, or the side's next.
fn follows(last: Option<At>, (side, number): At) -> bool {
    let first = matches!(number, None | Some(1));
    let Some((last_side, last_number)) = last else {
        return first;
    };
    let next_side = last_side.and_then(|s| char::from_u32(u32::from(s) + 1));
    (side == last_side && number.is_some() && number == last_number.map(|n| n + 1))
        || (first && side.is_some() && side == next_side)
}

/// `Side A`, `Side 2`, `Side One`, `Face B`, `Seite 1`, `Lado A`, `B-Side`, `Side AA`: the side's letter.
fn side_header(line: &str) -> Option<char> {
    let tokens: Vec<&str> = (line.split([' ', '-']).map(trim))
        .filter(|t| !t.is_empty())
        .collect();
    let name = match tokens[..] {
        [word, name] if SIDE_WORDS.iter().any(|w| word.eq_ignore_ascii_case(w)) => name,
        [name, word] if word.eq_ignore_ascii_case("side") => name,
        _ => return None,
    };
    if name.eq_ignore_ascii_case("AA") {
        return Some('B');
    }
    if let [letter @ b'A'..=b'Z'] = name.to_ascii_uppercase().as_bytes() {
        return Some(char::from(*letter));
    }
    let words = ["one", "two", "three", "four", "five", "six"];
    let number = match words.iter().position(|w| name.eq_ignore_ascii_case(w)) {
        Some(i) => i as u8 + 1,
        None => name.parse::<u8>().ok().filter(|n| (1..=26).contains(n))?,
    };
    Some(char::from(b'A' + number - 1))
}

/// A side's letter alone, as labels print it big: `B`, `AA`.
fn bare_side(line: &str) -> Option<char> {
    match line {
        "AA" => Some('B'),
        _ => match line.as_bytes() {
            [letter @ b'A'..=b'Z'] => Some(char::from(*letter)),
            _ => None,
        },
    }
}

/// The track position starting the line, as printed and as a side and number, and the rest of the line: `A1`, a
/// letter or a number followed by `.`, `)` or ` - `, or a bare number under a side's header.
fn position(line: &str, side: Option<char>) -> Option<(String, At, &str)> {
    let (first, rest) = line.split_once(char::is_whitespace)?;
    let token = first.trim_end_matches(['.', ')', ':']);
    let (dashed, rest) = match rest.trim_start().strip_prefix(['-', '–']) {
        Some(after) => (true, after.trim_start()),
        None => (false, rest.trim_start()),
    };
    let separated = dashed || token.len() < first.len();
    let split = (token.find(|c: char| !c.is_ascii_uppercase())).unwrap_or(token.len());
    let (letters, digits) = token.split_at(split);
    let number: Option<u32> = match digits {
        "" => None,
        _ if digits.len() <= 2 && digits.bytes().all(|c| c.is_ascii_digit()) => {
            Some(digits.parse().unwrap())
        }
        _ => return None,
    };
    let at = match (letters, number) {
        ("AA", _) if number.is_some() || separated => (Some('B'), number),
        (letter, _) if letter.len() == 1 && (number.is_some() || separated) => {
            (letter.chars().next(), number)
        }
        ("", Some(n)) if separated || side.is_some() => {
            let printed = side.map_or(n.to_string(), |s| format!("{s}{n}"));
            return Some((printed, (side, number), rest));
        }
        _ => return None,
    };
    Some((token.to_string(), at, rest))
}

/// The title without the length ending it, `5:32` or `(4:10)`, and that length in seconds.
fn duration(rest: &str) -> (String, Option<u32>) {
    let (title, last) = rest.rsplit_once(char::is_whitespace).unwrap_or(("", rest));
    let seconds = (last.trim_matches(['(', ')', '[', ']']).split_once(':'))
        .filter(|(m, s)| {
            (1..=2).contains(&m.len())
                && s.len() == 2
                && m.bytes().chain(s.bytes()).all(|c| c.is_ascii_digit())
        })
        .map(|(m, s)| m.parse::<u32>().unwrap() * 60 + s.parse::<u32>().unwrap());
    let title = if seconds.is_some() { title } else { rest };
    (title.trim_end_matches([' ', '-', '–']).to_string(), seconds)
}

/// An EAN-13 or UPC-A of 12 or 13 digits whose last is their check digit.
fn is_ean(digits: &str) -> bool {
    if !(12..=13).contains(&digits.len()) {
        return false;
    }
    let mut digits = digits.bytes().rev().map(|d| u32::from(d - b'0'));
    let check = digits.next().unwrap();
    let sum: u32 = digits
        .zip([3, 1].into_iter().cycle())
        .map(|(d, w)| d * w)
        .sum();
    (10 - sum % 10) % 10 == check
}

/// A barcode printed under its bars, its digits grouped: `0 42284 63262 5`.
fn barcode(line: &str) -> Option<String> {
    let tokens: Vec<&str> = line.split([' ', '-']).collect();
    (0..tokens.len()).find_map(|from| {
        let mut digits = String::new();
        for token in &tokens[from..] {
            if token.is_empty() || !token.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            digits.push_str(token);
            if digits.len() > 13 {
                return None;
            }
            if is_ean(&digits) {
                return Some(digits);
            }
        }
        None
    })
}

/// Every label-style code, `STR 12345`, `XL-123`, `ZTT 12IS 1`, scored: higher after `Cat. No.`, and on a label's
/// photo.
fn codes(texts: &[String]) -> impl Iterator<Item = (u8, String)> {
    texts.iter().flat_map(|text| {
        // Labels print their speed; sleeves' tracklists print side names too.
        let label = text
            .split_whitespace()
            .any(|t| trim(t).eq_ignore_ascii_case("RPM"));
        text.lines().flat_map(move |line| {
            let tokens: Vec<&str> = line.split_whitespace().map(trim).collect();
            let mut after_keyword = false;
            (0..tokens.len())
                .filter_map(|i| {
                    let keyword = matches!(
                        tokens[i].to_lowercase().as_str(),
                        "cat" | "cat.no" | "catalogue" | "catalog" | "no" | "nr" | "ref"
                    );
                    after_keyword |= keyword;
                    let code = code_at(&tokens[i..])?;
                    Some((2 * u8::from(after_keyword) + u8::from(label), code))
                })
                .collect::<Vec<_>>()
        })
    })
}

/// The code starting `tokens`: `XL-123` in one token, else letters, an optional `12IS`, then digits.
fn code_at(tokens: &[&str]) -> Option<String> {
    let first = tokens[0];
    let split = first
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(first.len());
    let (letters, rest) = first.split_at(split);
    let letters = letters.strip_suffix('-').unwrap_or(letters);
    if !is_prefix(letters) {
        return None;
    }
    if !rest.is_empty() {
        return is_number(rest).then(|| first.to_string());
    }
    let mixed = tokens.get(1).filter(|t| {
        t.starts_with(|c: char| c.is_ascii_digit())
            && t.chars().any(|c| c.is_ascii_uppercase())
            && t.chars()
                .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
    });
    let number = tokens.get(1 + usize::from(mixed.is_some()))?;
    is_number(number).then(|| match mixed {
        Some(mixed) => format!("{first} {mixed} {number}"),
        None => format!("{first} {number}"),
    })
}

fn is_prefix(letters: &str) -> bool {
    (2..=6).contains(&letters.len())
        && letters.bytes().all(|c| c.is_ascii_uppercase())
        && !NOT_PREFIXES.contains(&letters)
}

/// Up to six digits, not a year.
fn is_number(token: &str) -> bool {
    (1..=6).contains(&token.len())
        && token.bytes().all(|c| c.is_ascii_digit())
        && as_year(token).is_none()
}

/// Every year standing alone, and whether ℗ or © marks it.
fn years(texts: &[String]) -> impl Iterator<Item = (bool, String)> {
    lines(texts).flat_map(|line| {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        (0..tokens.len())
            .filter_map(|i| {
                let year = as_year(trim(tokens[i].trim_start_matches(['℗', '©'])))?;
                let marked = tokens[i.saturating_sub(2)..=i].iter().any(|t| {
                    let t = t.to_lowercase();
                    t.contains(['℗', '©']) || t.contains("(p)") || t.contains("(c)")
                });
                Some((marked, year.to_string()))
            })
            .collect::<Vec<_>>()
    })
}

fn as_year(token: &str) -> Option<&str> {
    let year = (token.len() == 4 && token.bytes().all(|c| c.is_ascii_digit()))
        .then(|| token.parse::<u32>().unwrap())?;
    (1900..2100).contains(&year).then_some(token)
}

/// Without the punctuation around it: `(STR-12345),` is `STR-12345`.
fn trim(token: &str) -> &str {
    token.trim_matches(|c: char| ",.;:()[]\"'".contains(c))
}
