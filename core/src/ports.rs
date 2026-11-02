use std::any::Any;
use std::io::{Seek, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};

use anyhow::Result;
use rtrb::{Consumer, Producer};

use crate::album::{Album, Export, Format};
use crate::levels::Level;
use crate::release::{Candidate, Criteria, Release, Source};
use crate::ripper::Second;

pub struct Input {
    pub id: String,
    pub name: String,
    pub channels: u16,
}

/// What went wrong while capturing, counted from the audio callback.
#[derive(Default)]
pub struct Glitches {
    /// Frames lost because the take's writer fell behind.
    pub dropped: AtomicU64,
    pub errors: AtomicU64,
    /// The input went away: the recording ends on the frames it gave.
    pub unplugged: AtomicBool,
}

pub struct Opened {
    pub rate: u32,
    /// Closes the stream when dropped.
    pub stream: Box<dyn Any + Send>,
}

pub trait Capture: Send + Sync {
    fn inputs(&self) -> Result<Vec<Input>>;
    /// Opens `input`, the system's default when `None`, at `rate` or as `inputs::sample_rate` picks one, never
    /// resampled: the frames of its channels `2·pair` and `2·pair + 1`, as `inputs::stereo` takes them, are pushed
    /// to `frames` from the audio callback. While `monitor` is set, they are played on the default output too, at once.
    fn open(
        &self,
        input: Option<&str>,
        pair: usize,
        rate: Option<u32>,
        frames: Producer<[f32; 2]>,
        monitor: Arc<AtomicBool>,
        glitches: Arc<Glitches>,
    ) -> Result<Opened>;
}

/// The system's audio output.
pub trait Playback: Send + Sync {
    /// Opens the default output at `rate` when it plays it, else at its own: its callback pulls `frames`, silence
    /// when they run out, and counts those pulled in `played`.
    fn open(&self, rate: u32, frames: Consumer<[f32; 2]>, played: Arc<AtomicU64>)
    -> Result<Opened>;
}

/// Albums, their sides' takes, and the tracks exported from them.
pub trait Store: Send + Sync {
    /// Every album that can be read.
    fn albums(&self) -> Result<Vec<Album>>;
    fn album(&self, id: &str) -> Result<Album>;
    fn save(&self, album: &Album) -> Result<()>;
    fn delete(&self, album: &str) -> Result<()>;
    fn record(&self, album: &str, file: &str, rate: u32) -> Result<Box<dyn TakeWriter>>;
    fn levels(&self, album: &str, file: &str) -> Result<Vec<Level>>;
    /// How many frames of the take are readable.
    fn take_frames(&self, album: &str, file: &str) -> Result<u64>;
    /// Hands `frames` of the take from frame `start` to `chunk`, a few at a time.
    fn read(
        &self,
        album: &str,
        file: &str,
        start: u64,
        frames: u64,
        chunk: &mut dyn FnMut(&[[f32; 2]]),
    ) -> Result<()>;
    fn remove_take(&self, album: &str, file: &str) -> Result<()>;
    /// Encodes the track of `export` through its chain times `export.gain` into the music folder, tagged, as it reads
    /// it from the take: `progress` gets the share encoded so far.
    fn export(&self, album: &str, export: &Export, progress: &mut dyn FnMut(f32)) -> Result<()>;
    /// Keeps a JPEG, a cover or a photo, as `file` in the album's folder.
    fn save_image(&self, album: &str, file: &str, jpeg: &[u8]) -> Result<()>;
    /// Drops the JPEG `file` from the album's folder.
    fn remove_image(&self, album: &str, file: &str) -> Result<()>;
    /// Keeps what the recording of the take `file` heard and decided each second, beside it.
    fn save_log(&self, album: &str, file: &str, log: &[Second]) -> Result<()>;
    /// The user's collection as last saved: empty before.
    fn collection(&self) -> Result<Vec<Candidate>>;
    fn save_collection(&self, collection: &[Candidate]) -> Result<()>;
}

/// Encodes tracks into files of a lossless format.
pub trait Encoder: Send + Sync {
    /// Writes the file of `format` holding the `count` frames, 24-bit stereo at `rate`, into `out`, tagged by `tag`.
    fn encode(
        &self,
        format: Format,
        rate: u32,
        frames: &mut dyn Pcm,
        count: u64,
        tag: Tag,
        out: &mut dyn Output,
    ) -> Result<()>;
}

/// Makes a file of an encoder, or its header without the audio, into the same tagged.
pub type Tag<'a> = &'a dyn Fn(Vec<u8>) -> Result<Vec<u8>>;

/// Where an encoder writes a file, going back to its header once the audio is known.
pub trait Output: Write + Seek {}

impl<T: Write + Seek> Output for T {}

/// A track's 24-bit stereo frames, produced as they are asked for.
pub trait Pcm {
    /// The next `frames` frames, fewer only at the end of the track: none once it is over.
    fn next(&mut self, frames: usize) -> Result<&[[i32; 2]]>;
}

/// A catalogue of releases: Discogs, MusicBrainz.
pub trait Catalog: Send + Sync {
    fn source(&self) -> Source;
    fn search(&self, criteria: &Criteria) -> Result<Vec<Candidate>>;
    fn release(&self, id: &str) -> Result<Release>;
    fn image(&self, url: &str) -> Result<Vec<u8>>;
}

/// The releases the user owns, on their Discogs account.
pub trait Collection: Send + Sync {
    /// Each release once, however many copies the user has.
    fn releases(&self) -> Result<Vec<Candidate>>;
    fn add(&self, release: &str) -> Result<()>;
}

/// Releases holding a recording, found by its sound: AcoustID.
pub trait Fingerprints: Send + Sync {
    /// `mono` is up to the first two minutes of a track at `FINGERPRINT_RATE`; `seconds` the whole track's length.
    fn releases(&self, mono: &[i16], seconds: u32) -> Result<Vec<Candidate>>;
    /// Contributes the fingerprints in the name of the user whose API key is `user`: returns each submission's
    /// id, in order.
    fn submit(&self, user: &str, submissions: &[Submission]) -> Result<Vec<u64>>;
    fn submission_status(&self, ids: &[u64]) -> Result<Vec<SubmissionStatus>>;
}

/// A recording's sound, to fingerprint for the catalogue.
pub struct Submission {
    /// As `Fingerprints::releases` takes them.
    pub mono: Vec<i16>,
    pub seconds: u32,
    pub musicbrainz_recording: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SubmissionStatus {
    pub id: u64,
    pub status: SubmissionState,
    /// The AcoustID it was imported into.
    pub acoustid: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SubmissionState {
    Pending,
    Imported,
}

/// What fingerprints are taken at: Chromaprint's own rate, so the adapter resamples nothing.
pub const FINGERPRINT_RATE: u32 = 11_025;

/// An audio file's sound, decoded as it is pulled.
pub struct Audio {
    pub rate: u32,
    /// As the file tells it, when it does.
    pub frames: Option<u64>,
    /// Decoded from MP3 or AAC: not the sound of the record.
    pub lossy: bool,
    /// Its stereo frames, a few at a time.
    pub pcm: Decoding,
}

pub type Decoding = Box<dyn Iterator<Item = Result<Vec<[f32; 2]>>> + Send>;

pub trait TakeWriter: Send {
    fn write(&mut self, frames: &[[f32; 2]], levels: &[Level]) -> Result<()>;
    /// Makes what is written so far readable, should the app be killed.
    fn flush(&mut self) -> Result<()>;
    fn finish(self: Box<Self>) -> Result<()>;
}
