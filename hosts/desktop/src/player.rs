//! The Mac app's player over the core's: songs are tracks of the takes, played through their sound from the side's
//! playhead, the next one of the same side heard on without a gap.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use rip_core::album::{exported_artist, exported_title, track_position};
use rip_core::{Album, Ripper};

pub struct Song {
    pub album: String,
    pub side: usize,
    pub start: u64,
    pub end: u64,
    pub rate: u32,
    pub title: String,
    pub artist: String,
    pub album_title: String,
    /// `A1`, as the export names it.
    pub position: String,
    pub cover: Option<PathBuf>,
}

impl Song {
    pub fn seconds(&self) -> f64 {
        (self.end - self.start) as f64 / f64::from(self.rate)
    }
}

/// The album's tracks in order, as songs, but those of the sides whose take is not here (`takes`, by side).
pub fn songs(album: &Album, cover: Option<PathBuf>, takes: &[bool]) -> Vec<Song> {
    album
        .sides
        .iter()
        .enumerate()
        .filter(|(s, _)| takes[*s])
        .flat_map(|(s, side)| {
            let cover = cover.clone();
            side.tracks.iter().enumerate().map(move |(t, track)| Song {
                album: album.id.clone(),
                side: s,
                start: track.start,
                end: track.end,
                rate: side.rate,
                title: if track.title.is_empty() {
                    format!("Track {}", t + 1)
                } else {
                    track.title.clone()
                },
                artist: exported_artist(if track.artist.is_empty() {
                    &album.artist
                } else {
                    &track.artist
                })
                .to_string(),
                album_title: exported_title(&album.title).to_string(),
                position: track_position(s, t, side.tracks.len()),
                cover: cover.clone(),
            })
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Repeat {
    Off,
    All,
    One,
}

pub struct Player {
    ripper: Arc<Ripper>,
    pub queue: Vec<Song>,
    pub index: usize,
    pub playing: bool,
    pub elapsed: f64,
    pub shuffle: bool,
    pub repeat: Repeat,
}

impl Player {
    pub fn new(ripper: Arc<Ripper>) -> Self {
        Self {
            ripper,
            queue: Vec::new(),
            index: 0,
            playing: false,
            elapsed: 0.,
            shuffle: false,
            repeat: Repeat::Off,
        }
    }

    pub fn current(&self) -> Option<&Song> {
        self.queue.get(self.index)
    }

    /// Plays `songs` from song `start`, the others after it in a random order when shuffling.
    pub fn play(&mut self, mut songs: Vec<Song>, start: usize) -> Result<()> {
        if self.shuffle {
            let first = songs.remove(start);
            shuffle(&mut songs);
            songs.insert(0, first);
            self.index = 0;
        } else {
            self.index = start;
        }
        self.queue = songs;
        self.start_at(0.)
    }

    fn start_at(&mut self, seconds: f64) -> Result<()> {
        let Some(song) = self.current() else {
            return Ok(());
        };
        let from = song.start + (seconds * f64::from(song.rate)) as u64;
        self.ripper
            .play(&song.album, song.side, from, true, false)?;
        self.playing = true;
        self.elapsed = seconds;
        Ok(())
    }

    pub fn toggle(&mut self) -> Result<()> {
        if self.playing {
            self.ripper.pause()?;
            self.playing = false;
            Ok(())
        } else {
            self.start_at(self.elapsed)
        }
    }

    pub fn seek(&mut self, fraction: f64) -> Result<()> {
        let Some(song) = self.current() else {
            return Ok(());
        };
        let seconds = song.seconds() * fraction.clamp(0., 1.);
        if self.playing {
            self.start_at(seconds)
        } else {
            self.elapsed = seconds;
            Ok(())
        }
    }

    pub fn next(&mut self) -> Result<()> {
        if self.index + 1 < self.queue.len() {
            self.index += 1;
        } else if self.repeat == Repeat::All {
            self.index = 0;
        } else {
            return self.stop();
        }
        self.start_at(0.)
    }

    /// Back to the song's start, or to the song before within its first seconds.
    pub fn previous(&mut self) -> Result<()> {
        if self.elapsed < 3. && self.index > 0 {
            self.index -= 1;
        }
        self.start_at(0.)
    }

    pub fn stop(&mut self) -> Result<()> {
        self.playing = false;
        self.elapsed = 0.;
        self.ripper.stop_playback()
    }

    /// Reads the playhead and goes on at the song's end. False once nothing plays.
    pub fn tick(&mut self) -> Result<bool> {
        if !self.playing {
            return Ok(false);
        }
        let (Some(head), Some(song)) = (self.ripper.position(), self.current()) else {
            self.playing = false;
            return Ok(false);
        };
        if head.frame < song.end && head.playing {
            self.elapsed = (head.frame.saturating_sub(song.start)) as f64 / f64::from(song.rate);
            return Ok(true);
        }
        let (album, side, end) = (song.album.clone(), song.side, song.end);
        if self.repeat == Repeat::One {
            self.start_at(0.)?;
        } else if head.playing
            && let Some(next) = self.queue.get(self.index + 1)
            && next.album == album
            && next.side == side
            && next.start == end
        {
            // The side plays on into the next track.
            self.index += 1;
            self.elapsed = 0.;
        } else {
            self.next()?;
        }
        Ok(self.playing)
    }
}

/// Fisher–Yates over a xorshift seeded by the clock: a play order needs no better randomness.
fn shuffle<T>(items: &mut [T]) {
    let mut state = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64)
        | 1;
    for i in (1..items.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        items.swap(i, (state % (i as u64 + 1)) as usize);
    }
}
