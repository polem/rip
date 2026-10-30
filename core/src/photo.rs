//! Search criteria read off the text and barcodes recognised in a sleeve's and its labels' photos.

use crate::release::Criteria;

/// Words printed beside numbers on sleeves and labels that are no catalogue number's prefix.
const NOT_PREFIXES: [&str; 18] = [
    "SIDE", "LC", "LP", "EP", "CD", "RPM", "STEREO", "MONO", "CAT", "NO", "VOL", "DISC", "TRACK",
    "PART", "ISBN", "ISRC", "UPC", "EAN",
];

/// `texts` one per photo, `barcodes` as the scanner decoded them: only what is plainly there is kept, the label,
/// artist and title are left to the search.
pub fn criteria(texts: &[String], barcodes: &[String]) -> Criteria {
    Criteria {
        barcode: barcodes
            .iter()
            .map(|b| b.trim())
            .find(|b| b.bytes().all(|c| c.is_ascii_digit()) && is_ean(b))
            .map(str::to_string)
            .or_else(|| texts.iter().flat_map(|t| t.lines()).find_map(barcode)),
        catalogue_number: catalogue_number(texts),
        year: year(texts),
        ..Criteria::default()
    }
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

/// The likeliest label-style code, `STR 12345`, `XL-123`, `ZTT 12IS 1`: one after `Cat. No.` first, then one on a
/// label's photo, then the first found.
fn catalogue_number(texts: &[String]) -> Option<String> {
    let mut best: Option<(u8, String)> = None;
    for text in texts {
        // Labels print their speed; sleeves' tracklists print side names too.
        let label = text
            .split_whitespace()
            .any(|t| trim(t).eq_ignore_ascii_case("RPM"));
        for line in text.lines() {
            let tokens: Vec<&str> = line.split_whitespace().map(trim).collect();
            let mut after_keyword = false;
            for i in 0..tokens.len() {
                let keyword = matches!(
                    tokens[i].to_lowercase().as_str(),
                    "cat" | "cat.no" | "catalogue" | "catalog" | "no" | "nr" | "ref"
                );
                after_keyword |= keyword;
                let Some(code) = code_at(&tokens[i..]) else {
                    continue;
                };
                let score = 2 * u8::from(after_keyword) + u8::from(label);
                if best.as_ref().is_none_or(|(s, _)| score > *s) {
                    best = Some((score, code));
                }
            }
        }
    }
    best.map(|(_, code)| code)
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

/// A year after ℗ or ©, else the first standing alone.
fn year(texts: &[String]) -> Option<String> {
    let mut alone = None;
    for line in texts.iter().flat_map(|t| t.lines()) {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        for (i, token) in tokens.iter().enumerate() {
            let Some(year) = as_year(trim(token.trim_start_matches(['℗', '©']))) else {
                continue;
            };
            let marked = tokens[i.saturating_sub(2)..=i].iter().any(|t| {
                let t = t.to_lowercase();
                t.contains(['℗', '©']) || t.contains("(p)") || t.contains("(c)")
            });
            if marked {
                return Some(year.to_string());
            }
            alone.get_or_insert(year.to_string());
        }
    }
    alone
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
