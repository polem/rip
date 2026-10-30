//! What a rip gives back to the catalogues it was identified with.

use crate::album::{Album, side_name};

/// MusicBrainz's release-url relationship type "Discogs".
const DISCOGS_LINK_TYPE: &str = "76";

/// A page whose form, posted as soon as it loads, opens MusicBrainz's release editor filled with the album: one
/// medium per disc, its tracks numbered as printed, their lengths as measured.
pub fn musicbrainz_seed(album: &Album) -> String {
    let mut fields: Vec<(String, String)> = Vec::new();
    let mut field = |name: &str, value: &str| fields.push((name.to_string(), value.to_string()));
    field("name", &album.title);
    field("artist_credit.names.0.name", &album.artist);
    field("labels.0.name", &album.label);
    field("labels.0.catalog_number", &album.catalogue_number);
    field(
        "barcode",
        match album.barcode.trim() {
            "" => "none",
            barcode => barcode,
        },
    );
    if album.year.parse::<u32>().is_ok() {
        field("events.0.date.year", &album.year);
    }
    if let country @ [_, _] = album.country.as_bytes()
        && country.iter().all(u8::is_ascii_uppercase)
    {
        field(
            "events.0.country",
            match album.country.as_str() {
                "UK" => "GB",
                country => country,
            },
        );
    }
    for (disc, sides) in album.sides.chunks(2).enumerate() {
        let medium = format!("mediums.{disc}");
        field(
            &format!("{medium}.format"),
            format!("{} Vinyl", album.size).trim_start(),
        );
        let tracks = sides.iter().enumerate().flat_map(|(s, side)| {
            (side.tracks.iter().enumerate()).map(move |(t, track)| (disc * 2 + s, side, t, track))
        });
        for (n, (s, side, t, track)) in tracks.enumerate() {
            let prefix = format!("{medium}.track.{n}");
            let number = match side.tracks.len() {
                1 => side_name(s),
                _ => format!("{}{}", side_name(s), t + 1),
            };
            let seconds = ((track.end - track.start) as f64 / f64::from(side.rate)).round() as u64;
            field(&format!("{prefix}.name"), &track.title);
            field(&format!("{prefix}.number"), &number);
            field(
                &format!("{prefix}.length"),
                &format!("{:02}:{:02}", seconds / 60, seconds % 60),
            );
            if !track.artist.is_empty() {
                field(
                    &format!("{prefix}.artist_credit.names.0.name"),
                    &track.artist,
                );
            }
        }
    }
    if let Some(id) = &album.discogs_id {
        field(
            "urls.0.url",
            &format!("https://www.discogs.com/release/{id}"),
        );
        field("urls.0.link_type", DISCOGS_LINK_TYPE);
    }
    field(
        "edit_note",
        "Seeded from a vinyl rip by Rip (https://github.com/polem/rip); durations measured from the record.",
    );
    field("redirect_uri", "rip://musicbrainz");
    let inputs: String = (fields.iter())
        .map(|(name, value)| {
            format!(
                "<input type=\"hidden\" name=\"{}\" value=\"{}\">\n",
                escape(name),
                escape(value)
            )
        })
        .collect();
    format!(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>Add to MusicBrainz</title></head>\n\
         <body onload=\"document.forms[0].submit()\">\n\
         <form method=\"post\" action=\"https://musicbrainz.org/release/add\" accept-charset=\"utf-8\">\n\
         {inputs}<noscript><button>Add to MusicBrainz</button></noscript>\n</form></body></html>\n"
    )
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::album::{Side, Track};

    fn side(file: &str, tracks: &[(&str, u64)]) -> Side {
        let mut start = 0;
        Side {
            file: file.to_string(),
            rate: 10,
            frames: tracks.iter().map(|(_, frames)| frames).sum(),
            tracks: (tracks.iter())
                .map(|&(title, frames)| {
                    start += frames;
                    Track {
                        start: start - frames,
                        end: start,
                        title: title.to_string(),
                        ..Track::default()
                    }
                })
                .collect(),
            speed: None,
            music: Vec::new(),
        }
    }

    #[test]
    fn the_seed_fills_one_vinyl_medium_per_disc_with_escaped_values() {
        let album = Album {
            artist: "Daft Punk".to_string(),
            title: "Homework".to_string(),
            year: "1997".to_string(),
            label: "Virgin".to_string(),
            catalogue_number: "V 2821".to_string(),
            country: "UK".to_string(),
            discs: 2,
            size: "12\"".to_string(),
            discogs_id: Some("4183".to_string()),
            sides: vec![
                side(
                    "side-a.wav",
                    &[("Daftendirekt", 1645), ("WDPK 83.7 FM", 284)],
                ),
                side("side-b.wav", &[("Revolution 909", 3352)]),
                side("side-c.wav", &[("Rock'n Roll & <Fun>", 2396)]),
                side("side-d.wav", &[("Teachers \"Live\"", 1704)]),
            ],
            ..Album::default()
        };

        let html = musicbrainz_seed(&album);

        for input in [
            r#"name="name" value="Homework""#,
            r#"name="artist_credit.names.0.name" value="Daft Punk""#,
            r#"name="labels.0.name" value="Virgin""#,
            r#"name="labels.0.catalog_number" value="V 2821""#,
            r#"name="barcode" value="none""#,
            r#"name="events.0.date.year" value="1997""#,
            r#"name="events.0.country" value="GB""#,
            r#"name="mediums.0.format" value="12&quot; Vinyl""#,
            r#"name="mediums.0.track.0.name" value="Daftendirekt""#,
            r#"name="mediums.0.track.0.number" value="A1""#,
            r#"name="mediums.0.track.0.length" value="02:45""#,
            r#"name="mediums.0.track.1.number" value="A2""#,
            r#"name="mediums.0.track.2.number" value="B""#,
            r#"name="mediums.0.track.2.length" value="05:35""#,
            r#"name="mediums.1.format" value="12&quot; Vinyl""#,
            r#"name="mediums.1.track.0.name" value="Rock&#39;n Roll &amp; &lt;Fun&gt;""#,
            r#"name="mediums.1.track.0.number" value="C""#,
            r#"name="mediums.1.track.0.length" value="04:00""#,
            r#"name="mediums.1.track.1.name" value="Teachers &quot;Live&quot;""#,
            r#"name="mediums.1.track.1.number" value="D""#,
            r#"name="urls.0.url" value="https://www.discogs.com/release/4183""#,
            r#"name="urls.0.link_type" value="76""#,
            r#"name="redirect_uri" value="rip://musicbrainz""#,
        ] {
            assert!(html.contains(input), "{input} missing from {html}");
        }
        assert!(
            html.contains(r#"<form method="post" action="https://musicbrainz.org/release/add""#)
        );
    }
}
