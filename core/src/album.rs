use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Album {
    pub id: String,
    pub artist: String,
    pub title: String,
    pub year: String,
    pub sides: Vec<Side>,
}

/// One side of the record, recorded in one take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Side {
    /// The take's file in the album's folder.
    pub file: String,
    pub rate: u32,
    pub frames: u64,
    pub tracks: Vec<Track>,
}

/// A track's frames in its side's take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub start: u64,
    pub end: u64,
    pub title: String,
}

/// A track to encode from a take into the music folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Export {
    pub file: String,
    pub start: u64,
    pub end: u64,
    /// Relative to the music folder.
    pub path: String,
    /// Vorbis comments.
    pub tags: Vec<(String, String)>,
}

/// A, B, C… as printed on the labels.
pub fn side_name(index: usize) -> String {
    char::from(b'A' + (index % 26) as u8).to_string()
}

impl Side {
    /// Splits the track heard at `frame` in two there.
    pub fn split_at(&mut self, frame: u64) {
        if let Some(i) = self
            .tracks
            .iter()
            .position(|t| t.start < frame && frame < t.end)
        {
            let end = std::mem::replace(&mut self.tracks[i].end, frame);
            self.tracks.insert(
                i + 1,
                Track {
                    start: frame,
                    end,
                    title: String::new(),
                },
            );
        }
    }

    /// Joins track `index` with the one after it.
    pub fn merge_with_next(&mut self, index: usize) {
        if index + 1 < self.tracks.len() {
            let next = self.tracks.remove(index + 1);
            self.tracks[index].end = next.end;
        }
    }
}

impl Album {
    /// Every track of every side, numbered across the record, as `Artist/Album (Year)/A1 - Title.flac`.
    pub fn exports(&self) -> Vec<Export> {
        let artist = or(&self.artist, "Unknown Artist");
        let album = or(&self.title, "Unknown Album");
        let year = self.year.trim();
        let folder = match year {
            "" => format!("{}/{}", file_name(artist), file_name(album)),
            year => format!("{}/{} ({year})", file_name(artist), file_name(album)),
        };
        let tracks: Vec<_> = (self.sides.iter().enumerate())
            .flat_map(|(s, side)| {
                (side.tracks.iter().enumerate())
                    .map(move |(t, track)| (side, format!("{}{}", side_name(s), t + 1), track))
            })
            .collect();
        let total = tracks.len();
        tracks
            .into_iter()
            .enumerate()
            .map(|(i, (side, position, track))| {
                let number = i + 1;
                let title = match track.title.trim() {
                    "" => format!("Track {number}"),
                    title => title.to_string(),
                };
                let mut tags = vec![
                    ("ARTIST", artist.to_string()),
                    ("ALBUMARTIST", artist.to_string()),
                    ("ALBUM", album.to_string()),
                    ("TITLE", title.clone()),
                    ("TRACKNUMBER", number.to_string()),
                    ("TRACKTOTAL", total.to_string()),
                ];
                if !year.is_empty() {
                    tags.push(("DATE", year.to_string()));
                }
                Export {
                    file: side.file.clone(),
                    start: track.start,
                    end: track.end,
                    path: format!("{folder}/{position} - {}.flac", file_name(&title)),
                    tags: tags.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
                }
            })
            .collect()
    }
}

fn or<'a>(value: &'a str, default: &'a str) -> &'a str {
    match value.trim() {
        "" => default,
        value => value,
    }
}

/// `name` without the characters FAT, NTFS or HFS refuse, nor the dots and spaces Windows strips from the end.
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
    name.trim_end_matches(['.', ' ']).trim_start().to_string()
}
