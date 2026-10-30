//! The ripper for the mobile apps, through UniFFI.

#[cfg(target_os = "android")]
mod android;

use std::sync::Arc;

use capture_cpal::Cpal;
use rip_core::ports::Input;
use rip_core::{Album, Side, Status, Track};
use store_files::Files;

uniffi::setup_scaffolding!();

#[uniffi::remote(Record)]
pub struct Album {
    pub id: String,
    pub artist: String,
    pub title: String,
    pub year: String,
    pub sides: Vec<Side>,
}

#[uniffi::remote(Record)]
pub struct Side {
    pub file: String,
    pub rate: u32,
    pub frames: u64,
    pub tracks: Vec<Track>,
}

#[uniffi::remote(Record)]
pub struct Track {
    pub start: u64,
    pub end: u64,
    pub title: String,
}

#[uniffi::remote(Record)]
pub struct Input {
    pub id: String,
    pub name: String,
    pub channels: u16,
}

#[uniffi::remote(Record)]
pub struct Status {
    pub recording: bool,
    pub rate: u32,
    pub frames: u64,
    pub peak_left: f32,
    pub peak_right: f32,
    pub dropped: u64,
    pub errors: u64,
}

#[derive(Debug, uniffi::Error)]
pub enum RipError {
    Failed { reason: String },
}

impl std::fmt::Display for RipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self::Failed { reason } = self;
        f.write_str(reason)
    }
}

impl std::error::Error for RipError {}

impl From<anyhow::Error> for RipError {
    fn from(e: anyhow::Error) -> Self {
        Self::Failed {
            reason: format!("{e:#}"),
        }
    }
}

type Result<T> = std::result::Result<T, RipError>;

#[derive(uniffi::Object)]
pub struct Ripper(rip_core::Ripper);

#[uniffi::export]
impl Ripper {
    /// Albums and their takes are kept in `library`; tracks are exported into `music`.
    #[uniffi::constructor]
    pub fn new(library: String, music: String) -> Arc<Self> {
        Arc::new(Self(rip_core::Ripper::new(
            Arc::new(Cpal),
            Arc::new(Files::new(library, music)),
        )))
    }

    pub fn inputs(&self) -> Result<Vec<Input>> {
        Ok(self.0.inputs()?)
    }

    pub fn albums(&self) -> Result<Vec<Album>> {
        Ok(self.0.albums()?)
    }

    pub fn create_album(&self) -> Result<Album> {
        Ok(self.0.create_album()?)
    }

    pub fn save_album(&self, album: Album) -> Result<()> {
        Ok(self.0.save_album(&album)?)
    }

    pub fn delete_album(&self, id: String) -> Result<()> {
        Ok(self.0.delete_album(&id)?)
    }

    pub fn start(&self, album: String, input: Option<String>) -> Result<()> {
        Ok(self.0.start(&album, input.as_deref())?)
    }

    pub fn status(&self) -> Status {
        self.0.status()
    }

    pub fn stop(&self) -> Result<Album> {
        Ok(self.0.stop()?)
    }

    pub fn delete_side(&self, album: String, side: u32) -> Result<Album> {
        Ok(self.0.delete_side(&album, side as usize)?)
    }

    pub fn overview(&self, album: String, side: u32, buckets: u32) -> Result<Vec<f32>> {
        Ok(self.0.overview(&album, side as usize, buckets as usize)?)
    }

    pub fn resplit(&self, album: String, side: u32, count: Option<u32>) -> Result<Album> {
        Ok(self
            .0
            .resplit(&album, side as usize, count.map(|c| c as usize))?)
    }

    pub fn split_at(&self, album: String, side: u32, frame: u64) -> Result<Album> {
        Ok(self.0.split_at(&album, side as usize, frame)?)
    }

    pub fn merge_with_next(&self, album: String, side: u32, track: u32) -> Result<Album> {
        Ok(self
            .0
            .merge_with_next(&album, side as usize, track as usize)?)
    }

    /// Blocks until every track is encoded: call it off the main thread.
    pub fn export(&self, album: String) -> Result<Vec<String>> {
        Ok(self.0.export(&album)?)
    }
}

/// A, B, C… for side `index`.
#[uniffi::export]
pub fn side_name(index: u32) -> String {
    rip_core::album::side_name(index as usize)
}
