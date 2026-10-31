//! Names as sleeves print them, made into names as taggers want them: shouted capitals in title case, a version
//! in brackets after its title, guests after `feat.` in the artist; the credits printed beside them; and what a
//! search for the release goes by.

use crate::album::{Album, Field};
use crate::photo::Reading;
use crate::release::Criteria;

/// Kept in capitals in a shouted name, beside the words of three letters at most without a vowel (`DJ`, `KLF`).
const ACRONYMS: [&str; 4] = ["EP", "UK", "USA", "VIP"];
/// Words without a vowel that are no acronym.
const ABBREVIATIONS: [&str; 7] = ["MR", "MRS", "MS", "DR", "ST", "JR", "SR"];
/// Left in lower case inside a title, as MusicBrainz's English style wants.
const SMALL_WORDS: [&str; 13] = [
    "a", "an", "and", "as", "at", "but", "by", "for", "in", "nor", "of", "or", "the",
];
/// The last word of a version printed after a dash: `Title - Dub`.
const VERSIONS: [&str; 17] = [
    "mix",
    "remix",
    "rmx",
    "dub",
    "edit",
    "version",
    "instrumental",
    "acapella",
    "cappella",
    "reprise",
    "rework",
    "remaster",
    "remastered",
    "live",
    "vip",
    "vocal",
    "extended",
];
/// Words naming no remixer before `Remix`: `Original Club Remix`.
const GENERIC: [&str; 14] = [
    "original",
    "extended",
    "club",
    "radio",
    "dub",
    "vocal",
    "instrumental",
    "album",
    "single",
    "main",
    "full",
    "short",
    "long",
    "edit",
];

/// A title as printed, `DJ SNEAK - YOU CAN'T HIDE (VOCAL MIX)`, in its parts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Name {
    /// Printed before the title, `Artist - Title`; empty otherwise.
    pub artist: String,
    pub title: String,
    /// In printed order: `Vocal Mix`.
    pub versions: Vec<String>,
    /// Who it features, after `feat.`.
    pub featuring: String,
    /// Named by a version: `Armand Van Helden` in `(Armand Van Helden Remix)`.
    pub remixer: String,
}

impl Name {
    /// `Title (Version)`, as Picard writes it.
    pub fn titled(&self) -> String {
        let versions = self.versions.iter().map(|v| format!(" ({v})"));
        std::iter::once(self.title.clone())
            .chain(versions)
            .collect()
    }
}

/// The parts of a printed title, cased as `case` does.
pub fn title(printed: &str) -> Name {
    let mut base = case(printed);
    let mut groups = Vec::new();
    while let Some(close) = base.strip_suffix([')', ']']) {
        let mut depth = 0;
        let Some(open) = close.rfind(|c| match c {
            ')' | ']' => {
                depth += 1;
                false
            }
            '(' | '[' if depth > 0 => {
                depth -= 1;
                false
            }
            c => c == '(' || c == '[',
        }) else {
            break;
        };
        groups.insert(0, close[open + 1..].trim().to_string());
        base = close[..open].trim_end().to_string();
    }
    let mut name = Name::default();
    let dashed = base.replace(" – ", " - ").replace(" — ", " - ");
    let mut parts: Vec<&str> = dashed.split(" - ").map(str::trim).collect();
    if parts.len() > 1 && is_version(parts[parts.len() - 1]) {
        groups.insert(0, parts.pop().unwrap().to_string());
    }
    if parts.len() > 1 {
        name.artist = parts.remove(0).to_string();
    }
    let title = parts.join(" - ");
    match title.split_once(" feat. ") {
        Some((title, guests)) => (name.title, name.featuring) = (title.into(), guests.into()),
        None => name.title = title,
    }
    for group in groups {
        match group.strip_prefix("feat. ") {
            Some(guests) => name.featuring = guests.to_string(),
            None => {
                if name.remixer.is_empty() {
                    name.remixer = remixer(&group);
                }
                name.versions.push(group);
            }
        }
    }
    name
}

/// A name in title case when shouted, all capitals, but for its acronyms and Roman numerals; `feat.` and `vs.`
/// spelt so whatever its case.
pub fn case(printed: &str) -> String {
    let shouted =
        printed.chars().any(char::is_alphabetic) && !printed.chars().any(char::is_lowercase);
    let words: Vec<&str> = printed.split_whitespace().collect();
    let mut cased: Vec<String> = Vec::with_capacity(words.len());
    for (i, word) in words.iter().enumerate() {
        let start = word.len() - word.trim_start_matches(['(', '[', '"']).len();
        let end = word
            .trim_end_matches([')', ']', '"', ',', ';', ':', '!', '?'])
            .len()
            .max(start);
        let (before, core, after) = (&word[..start], &word[start..end], &word[end..]);
        let lower = core.to_lowercase();
        let first = i == 0
            || start > 0
            || cased
                .last()
                .is_some_and(|w| w.ends_with([':', '-', '–', '—']));
        let core = match lower.as_str() {
            "feat" | "feat." | "ft" | "ft." | "featuring" => "feat.".to_string(),
            "vs" | "vs." => "vs.".to_string(),
            _ if !shouted || is_acronym(core) || is_roman(core) => core.to_string(),
            _ if SMALL_WORDS.contains(&lower.as_str()) && !first && i + 1 < words.len() => lower,
            "'n'" => lower,
            _ => lower
                .split('-')
                .map(capitalised)
                .collect::<Vec<_>>()
                .join("-"),
        };
        cased.push(format!("{before}{core}{after}"));
    }
    cased.join(" ")
}

/// What a sleeve's or label's lines credit: the remixer after `Remixed by`, the producer after `Produced by`, and
/// the line from its ℗, else its ©.
pub fn credits(lines: &[&str]) -> (String, String, String) {
    let find = |word: &str| (lines.iter().find_map(|l| credit(l, word))).unwrap_or_default();
    let copyright = (lines.iter().filter_map(|l| copyright(l)))
        .min_by_key(|c| !c.starts_with('℗'))
        .unwrap_or_default();
    (find("remix"), find("prod"), copyright)
}

/// The reading with its names cleaned: see `title` and `case`. A guest moves to the artist, `Artist feat. Guest`,
/// and an artist printed before a track's title to the track's.
pub fn clean(mut reading: Reading) -> Reading {
    let album = title(&reading.title);
    reading.artist = with_guests(&case(&reading.artist), "", &album.featuring);
    reading.title = match (album.artist.as_str(), reading.artist.as_str()) {
        ("", _) => album.titled(),
        (artist, "") => {
            reading.artist = artist.to_string();
            album.titled()
        }
        (artist, _) => format!("{artist} - {}", album.titled()),
    };
    reading.remixer = case(&reading.remixer);
    reading.producer = case(&reading.producer);
    for track in &mut reading.tracks {
        let name = title(&track.title);
        track.title = name.titled();
        let mut artist = case(&track.artist);
        match (name.artist.as_str(), artist.is_empty()) {
            ("", _) => {}
            (printed, true) if !printed.eq_ignore_ascii_case(&reading.artist) => {
                artist = name.artist
            }
            (_, true) => {}
            (printed, false) => track.title = format!("{printed} - {}", track.title),
        }
        track.artist = with_guests(&artist, &reading.artist, &name.featuring);
        track.remixer = match track.remixer.as_str() {
            "" => name.remixer,
            remixer => case(remixer),
        };
        track.producer = case(&track.producer);
    }
    reading
}

/// What searches for the album's release go by, strictest first: its barcode, its catalogue number with its label,
/// then alone, then its artist and title without guests nor versions, as the photos' language model proposed them
/// unless typed. A misread code, or a publisher read as the label, finds nothing and the next search goes on.
pub fn queries_from_photos(album: &Album) -> Vec<Criteria> {
    let known = |value: &str| Some(value.trim().to_string()).filter(|v| !v.is_empty());
    let catalogue_number = known(&album.catalogue_number);
    let reading = &album.reading;
    let typed = [Field::Artist, Field::Title]
        .iter()
        .any(|f| album.typed.contains(f));
    let (artist, title) = match reading.search_title.as_str() {
        searched if typed || searched.is_empty() => {
            let artist = case(&album.artist);
            let artist = artist
                .split_once(" feat. ")
                .map_or(artist.as_str(), |(a, _)| a)
                .to_string();
            (artist, title(&album.title).title)
        }
        searched => (reading.search_artist.clone(), searched.to_string()),
    };
    let queries = [
        Criteria {
            barcode: known(&album.barcode),
            ..Criteria::default()
        },
        Criteria {
            label: catalogue_number.as_ref().and(known(&album.label)),
            catalogue_number: catalogue_number.clone(),
            ..Criteria::default()
        },
        Criteria {
            catalogue_number,
            ..Criteria::default()
        },
        Criteria {
            artist: known(&artist),
            title: known(&title),
            ..Criteria::default()
        },
    ];
    let mut distinct = Vec::new();
    for query in queries {
        if query != Criteria::default() && !distinct.contains(&query) {
            distinct.push(query);
        }
    }
    distinct
}

/// `artist`, else `otherwise`, featuring `guests`.
fn with_guests(artist: &str, otherwise: &str, guests: &str) -> String {
    let artist = if artist.is_empty() { otherwise } else { artist };
    match guests {
        "" => artist.to_string(),
        guests => format!("{artist} feat. {guests}").trim_start().to_string(),
    }
}

/// A line holding only a version: `Dub`, `(Vocal Mix)`, `Bonus Beats`, `(Armand Van Helden Remix)`.
pub(crate) fn is_version_only(line: &str) -> bool {
    let line = line.trim();
    let bracketed = line.starts_with(['(', '[']) && line.ends_with([')', ']']);
    let inner = line.trim_matches(['(', ')', '[', ']']);
    let words: Vec<String> = inner.split_whitespace().map(str::to_lowercase).collect();
    !words.is_empty()
        && ((bracketed && is_version(inner))
            || (words.iter()).all(|w| {
                let w = w.as_str();
                VERSIONS.contains(&w) || GENERIC.contains(&w) || ["bonus", "beats"].contains(&w)
            }))
}

fn is_version(part: &str) -> bool {
    (part.split_whitespace().last()).is_some_and(|w| VERSIONS.contains(&w.to_lowercase().as_str()))
}

/// `Armand Van Helden` in `Armand Van Helden's Remix`, unless only generic words name the version.
fn remixer(version: &str) -> String {
    let lower = version.to_ascii_lowercase();
    let Some(named) = (lower
        .strip_suffix(" remix")
        .or_else(|| lower.strip_suffix(" rmx")))
    .map(|n| {
        version[..n.len()]
            .trim_end_matches("'s")
            .trim_end_matches("’s")
    }) else {
        return String::new();
    };
    match named
        .split_whitespace()
        .all(|w| GENERIC.contains(&w.to_lowercase().as_str()))
    {
        true => String::new(),
        false => named.to_string(),
    }
}

fn is_acronym(word: &str) -> bool {
    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
    ACRONYMS.contains(&word)
        || (word.len() <= 3
            && word.chars().all(|c| c.is_ascii_uppercase())
            && !word.contains(['A', 'E', 'I', 'O', 'U', 'Y'])
            && !ABBREVIATIONS.contains(&word))
        || (letters >= 2 && word.contains('.') && word.split('.').all(|p| p.chars().count() <= 1))
}

/// I to XXXIX: no other Roman letter, lest `MIX` or `DID` be one.
fn is_roman(word: &str) -> bool {
    let units = word.trim_start_matches('X');
    word.len() - units.len() <= 3
        && !word.is_empty()
        && ["", "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX"].contains(&units)
}

/// Its first letter in capitals, the others not: `Can't`, `'Til`.
fn capitalised(word: &str) -> String {
    let mut done = false;
    word.chars()
        .map(|c| match c.is_alphabetic() && !done {
            true => {
                done = true;
                c.to_uppercase().collect::<String>()
            }
            false => c.to_lowercase().collect(),
        })
        .collect()
}

/// The name after a word starting with `word`, then `by` or `:`: `Silk` in `Remixed by Silk.`, `Prod.: Silk`.
fn credit(line: &str, word: &str) -> Option<String> {
    // ASCII lower case keeps the byte offsets of `line`.
    let lower = line.to_ascii_lowercase();
    let at = lower.find(word)?;
    let rest = lower[at..].trim_start_matches(|c: char| c.is_ascii_alphabetic() || c == '.');
    let name = (rest.trim_start().strip_prefix("by ")).or_else(|| rest.strip_prefix(':'))?;
    let name = line[line.len() - name.len()..]
        .trim()
        .trim_end_matches(['.', ',', ';']);
    (!name.is_empty()).then(|| name.to_string())
}

/// The line from its ℗ or ©, `(P)` and `(C)` spelt so: `℗ 1997 Strictly Records Ltd.`.
fn copyright(line: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    let at = (line.find(['℗', '©'])).or_else(|| lower.find("(p)").or_else(|| lower.find("(c)")))?;
    let marked = line[at..]
        .replace("(P)", "℗")
        .replace("(p)", "℗")
        .replace("(C)", "©")
        .replace("(c)", "©");
    marked
        .chars()
        .any(char::is_alphabetic)
        .then(|| marked.trim().to_string())
}
