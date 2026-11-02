use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::photo::{Photo, Reading};
use crate::release::ReleaseTrack;
use crate::sound::Sound;
use crate::speed::SpeedCheck;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Album {
    pub id: String,
    pub artist: String,
    pub title: String,
    pub year: String,
    pub label: String,
    pub catalogue_number: String,
    pub barcode: String,
    pub country: String,
    pub remixer: String,
    pub producer: String,
    /// As printed: `℗ 1997 Strictly Records Ltd.`.
    pub copyright: String,
    /// Discs in the set, `DISCTOTAL`: sides A and B are disc 1, C and D disc 2.
    pub discs: u32,
    /// The discs' diameter: `7"`, `10"`, `12"`; empty when unknown.
    pub size: String,
    pub discogs_id: Option<String>,
    pub musicbrainz_id: Option<String>,
    /// The cover's file in the album's folder.
    pub cover: Option<String>,
    pub sides: Vec<Side>,
    pub sound: Sound,
    pub format: Format,
    /// The fields the user typed, which neither photos nor releases overwrite.
    pub typed: Vec<Field>,
    /// The sleeve's and labels' photos, as recognised.
    pub photos: Vec<Photo>,
    /// The photos' last reading: what the album holds of it is the next reading's to replace.
    pub reading: Reading,
    /// The lines etched in the run-out grooves, as photographed.
    pub runout: Vec<String>,
    /// The tracks of the release applied last.
    pub tracklist: Vec<ReleaseTrack>,
    pub last_export: Option<LastExport>,
}

/// An album's last successful export.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastExport {
    /// Of the tracks exported, as `exports` described them.
    pub fingerprint: u64,
    /// Seconds since the Unix epoch.
    pub at: u64,
}

/// Whether the music folder holds the album as it is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportState {
    Never,
    Current {
        at: u64,
    },
    /// Exported at `at`, changed since in what an export would write.
    Outdated {
        at: u64,
    },
}

/// An album's details the user types, photos and releases fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Field {
    Artist,
    Title,
    Year,
    Label,
    CatalogueNumber,
    Barcode,
}

impl Field {
    pub const ALL: [Field; 6] = [
        Field::Artist,
        Field::Title,
        Field::Year,
        Field::Label,
        Field::CatalogueNumber,
        Field::Barcode,
    ];
}

/// What tracks are exported as: lossless, 24-bit at their take's rate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    #[default]
    Flac,
    Alac,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Flac => "flac",
            Format::Alac => "m4a",
        }
    }
}

/// One side of the record, recorded in one take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Side {
    /// The take's file in the album's folder.
    pub file: String,
    pub rate: u32,
    pub frames: u64,
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub speed: Option<SpeedCheck>,
    /// The probability of music in each second of the take, when the host classified its sound while recording.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub music: Vec<f32>,
}

/// A track's frames in its side's take.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub start: u64,
    pub end: u64,
    pub title: String,
    /// Empty when it is the album's.
    pub artist: String,
    pub musicbrainz_recording: Option<String>,
    /// Its length on the release, in seconds.
    pub release_seconds: Option<u32>,
    pub bpm: Option<f64>,
    /// In standard notation: `Am`, `F#`.
    pub key: Option<String>,
    pub tuning_cents: Option<f32>,
    /// Overrides the album's.
    pub sound: Option<Sound>,
    pub grid: Option<BeatGrid>,
    /// Empty when it is the album's, as are its producer.
    pub remixer: String,
    pub producer: String,
}

/// A track's steady beat.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BeatGrid {
    pub bpm: f64,
    /// The first bar's frame in the side: it stays on the music when the track's bounds move.
    pub downbeat: u64,
}

/// What a handle dropped in the editor sticks to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapMode {
    Silence,
    Beat,
    Off,
}

/// How far before a beat a handle snapped to it lands, so the kick's attack is kept.
const BEAT_LEAD_MS: u64 = 5;

/// A track to encode from a take into the music folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Export {
    pub file: String,
    pub start: u64,
    pub end: u64,
    /// Relative to the music folder.
    pub folder: String,
    pub name: String,
    /// Vorbis comments.
    pub tags: Vec<(String, String)>,
    /// The front cover's file in the album's folder.
    pub cover: Option<String>,
    pub sound: Sound,
    /// Applied after `sound`'s chain: the album's normalising gain when `sound` normalises.
    pub gain: f32,
    pub format: Format,
}

/// A track encoded into the music folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Exported {
    /// Relative to the music folder.
    pub folder: String,
    pub name: String,
}

/// A, B, C… as printed on the labels.
pub fn side_name(index: usize) -> String {
    char::from(b'A' + (index % 26) as u8).to_string()
}

/// `A1` for track `track` of side `side` holding `tracks`, as an export names it: a side's only track is `A`.
pub fn track_position(side: usize, track: usize, tracks: usize) -> String {
    match tracks {
        1 => side_name(side),
        _ => format!("{}{}", side_name(side), track + 1),
    }
}

/// The album artist an export tags and files the album under.
pub fn exported_artist(artist: &str) -> &str {
    or(artist, "Unknown Artist")
}

/// The album title an export tags and files the album under.
pub fn exported_title(title: &str) -> &str {
    or(title, "Unknown Album")
}

impl Side {
    /// Splits the track heard at `frame` in two there.
    pub fn split_at(&mut self, frame: u64) -> Result<()> {
        let i = (self.tracks.iter())
            .position(|t| t.start < frame && frame < t.end)
            .with_context(|| format!("no track to split at frame {frame}"))?;
        let end = std::mem::replace(&mut self.tracks[i].end, frame);
        self.tracks.insert(
            i + 1,
            Track {
                start: frame,
                end,
                grid: self.tracks[i].grid,
                ..Track::default()
            },
        );
        Ok(())
    }

    /// Joins track `index` with the one after it.
    pub fn merge_with_next(&mut self, index: usize) -> Result<()> {
        ensure!(
            index + 1 < self.tracks.len(),
            "no track after track {index}"
        );
        let next = self.tracks.remove(index + 1);
        self.tracks[index].end = next.end;
        Ok(())
    }

    /// Moves cut `cut`, between track `cut` and the one after it, to `frame`: each keeps at least a second.
    pub fn move_cut(&mut self, cut: usize, frame: u64) -> Result<()> {
        ensure!(cut + 1 < self.tracks.len(), "no cut {cut}");
        let (before, after) = (&self.tracks[cut], &self.tracks[cut + 1]);
        ensure!(
            before.end == after.start,
            "tracks {cut} and {} do not touch",
            cut + 1
        );
        let second = u64::from(self.rate);
        let frame = frame
            .max(before.start + second)
            .min(after.end.saturating_sub(second));
        self.tracks[cut].end = frame;
        self.tracks[cut + 1].start = frame;
        Ok(())
    }

    /// Moves track `index`'s start or end, between its neighbours, the side's ends, and a second from its other end.
    pub fn trim(&mut self, index: usize, start: Option<u64>, end: Option<u64>) -> Result<()> {
        ensure!(index < self.tracks.len(), "no track {index}");
        let earliest = index.checked_sub(1).map_or(0, |i| self.tracks[i].end);
        let latest = self.tracks.get(index + 1).map_or(self.frames, |t| t.start);
        let second = u64::from(self.rate);
        let track = &mut self.tracks[index];
        if let Some(start) = start {
            track.start = start.max(earliest).min(track.end.saturating_sub(second));
        }
        if let Some(end) = end {
            track.end = end.min(latest).max(track.start + second);
        }
        Ok(())
    }

    /// Just before the beat nearest `frame` of the nearest track with a beat grid: `frame` when none has one.
    pub fn beat_near(&self, frame: u64) -> u64 {
        let distance =
            |t: &Track| t.start.saturating_sub(frame) + (frame + 1).saturating_sub(t.end);
        let Some(grid) = (self.tracks.iter())
            .filter(|t| t.grid.is_some())
            .min_by_key(|t| distance(t))
            .and_then(|t| t.grid)
        else {
            return frame;
        };
        let period = f64::from(self.rate) * 60.0 / grid.bpm;
        let beats = ((frame as f64 - grid.downbeat as f64) / period).round();
        let beat = (grid.downbeat as f64 + beats * period).max(0.0) as u64;
        beat.saturating_sub(u64::from(self.rate) * BEAT_LEAD_MS / 1000)
            .min(self.frames)
    }

    /// Leaves track `index` out, its frames left between its neighbours: a side keeps at least one track.
    pub fn remove_track(&mut self, index: usize) -> Result<()> {
        ensure!(index < self.tracks.len(), "no track {index}");
        ensure!(self.tracks.len() > 1, "a side keeps at least one track");
        self.tracks.remove(index);
        Ok(())
    }
}

impl Album {
    pub fn export_state(&self) -> ExportState {
        match self.last_export {
            None => ExportState::Never,
            Some(e) if e.fingerprint == fingerprint(&self.exports()) => {
                ExportState::Current { at: e.at }
            }
            Some(e) => ExportState::Outdated { at: e.at },
        }
    }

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

    /// Every track of every side as `Artist/Album (Year)/A1 - Title.flac` (or `.m4a`), numbered across the record,
    /// or within its disc when there are several, as Picard does: a side's only track is `A`, without a number.
    pub fn exports(&self) -> Vec<Export> {
        let artist = exported_artist(&self.artist);
        let album = exported_title(&self.title);
        let year = self.year.trim();
        let folder = match year {
            "" => format!("{}/{}", file_name(artist), file_name(album)),
            year => format!("{}/{} ({year})", file_name(artist), file_name(album)),
        };
        let discs = if self.discs > 1 {
            self.discs.to_string()
        } else {
            String::new()
        };
        let id = |id: &Option<String>| id.clone().unwrap_or_default();
        (self.sides.iter().enumerate())
            .flat_map(|(s, side)| {
                (side.tracks.iter().enumerate()).map(move |(t, track)| (s, side, t, track))
            })
            .map(|(s, side, t, track)| {
                let position = track_position(s, t, side.tracks.len());
                let (first, last) = match self.discs > 1 {
                    true => (s / 2 * 2, (s / 2 * 2 + 2).min(self.sides.len())),
                    false => (0, self.sides.len()),
                };
                let tracks = |sides: &[Side]| sides.iter().map(|s| s.tracks.len()).sum::<usize>();
                let number = tracks(&self.sides[first..s]) + t + 1;
                let total = tracks(&self.sides[first..last]).to_string();
                let title = match track.title.trim() {
                    "" => format!("Track {number}"),
                    title => title.to_string(),
                };
                let disc = match discs.as_str() {
                    "" => String::new(),
                    _ => (s / 2 + 1).to_string(),
                };
                let bpm = track.bpm.map(|bpm| format!("{bpm:.0}")).unwrap_or_default();
                let tags = [
                    ("ARTIST", or(&track.artist, artist)),
                    ("ALBUMARTIST", artist),
                    ("ALBUM", album),
                    ("TITLE", &title),
                    ("TRACKNUMBER", &number.to_string()),
                    ("TRACKTOTAL", &total),
                    ("DISCNUMBER", &disc),
                    ("DISCTOTAL", &discs),
                    ("DATE", year),
                    ("LABEL", self.label.trim()),
                    ("CATALOGNUMBER", self.catalogue_number.trim()),
                    ("BARCODE", self.barcode.trim()),
                    ("RELEASECOUNTRY", self.country.trim()),
                    ("MEDIA", "Vinyl"),
                    ("MUSICBRAINZ_ALBUMID", &id(&self.musicbrainz_id)),
                    ("MUSICBRAINZ_TRACKID", &id(&track.musicbrainz_recording)),
                    ("DISCOGS_RELEASE_ID", &id(&self.discogs_id)),
                    // No standard tag holds it: Picard keeps it only in its hidden `_musicbrainz_tracknumber`.
                    ("VINYLTRACK", &position),
                    ("BPM", &bpm),
                    ("INITIALKEY", track.key.as_deref().unwrap_or_default()),
                    ("REMIXER", or(&track.remixer, self.remixer.trim())),
                    ("PRODUCER", or(&track.producer, self.producer.trim())),
                    ("COPYRIGHT", self.copyright.trim()),
                ]
                .into_iter()
                .filter(|(_, v)| !v.is_empty())
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
                Export {
                    file: side.file.clone(),
                    start: track.start,
                    end: track.end,
                    folder: folder.clone(),
                    name: format!(
                        "{position} - {}.{}",
                        file_name(&title),
                        self.format.extension()
                    ),
                    tags,
                    cover: self.cover.clone(),
                    sound: track.sound.unwrap_or(self.sound),
                    gain: 1.0,
                    format: self.format,
                }
            })
            .collect()
    }
}

/// FNV-1a over the exports as printed: `DefaultHasher` may change with the toolchain, outdating every export.
pub fn fingerprint(exports: &[Export]) -> u64 {
    (format!("{exports:?}").bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

fn or<'a>(value: &'a str, default: &'a str) -> &'a str {
    match value.trim() {
        "" => default,
        value => value,
    }
}

/// `name` without the characters FAT, NTFS or HFS refuse, nor the dots and spaces Windows strips from the end:
/// never empty, which would make the path absolute.
fn file_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"/\:*?"<>|"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    match name.trim_end_matches(['.', ' ']).trim_start() {
        "" => "_".to_string(),
        name => name.to_string(),
    }
}
