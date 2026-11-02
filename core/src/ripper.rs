//! The use cases: albums, recording a side, playing it, identifying its release, editing its tracks, exporting
//! them.

use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, ensure};
use rip_analysis::Analyser;
use rtrb::{Consumer, Producer, RingBuffer};
use serde::Serialize;
use web_time::{Instant, SystemTime, UNIX_EPOCH};

use crate::album::{
    Album, BeatGrid, Export, Exported, Field, Format, LastExport, Side, SnapMode, Track,
    fingerprint, side_name,
};
use crate::inputs::MAX_RATE;
use crate::levels::{
    self, LEVELS_PER_SECOND, Level, Meter, SILENCE_DB, Silence, db, quantile, window,
};
use crate::locked_groove::LockedGroove;
use crate::loudness::{self, Loudness};
use crate::photo::{self, Photo, PhotoKind, Reading};
use crate::player::{Feed, Gains, Playhead, Playing, TrackWav, album_gain};
use crate::ports::{
    Audio, Capture, Catalog, Collection, Decoding, FINGERPRINT_RATE, Fingerprints, Glitches, Input,
    Opened, Playback, Store, Submission, SubmissionStatus, TakeWriter,
};
use crate::release::{Candidate, Criteria, Release, ReleaseTrack, Source};
use crate::sound::{Sound, normalising_gain};
use crate::threads::{self, JoinHandle};
use crate::{contributions, names, pressing, speed, split};

/// Frames buffered between the audio callback and the take's writer: four seconds at 96 kHz.
const BUFFER_FRAMES: usize = 4 * 96_000;
/// Frames buffered between the take's reader and the output: half a second at 192 kHz.
const PLAY_BUFFER_FRAMES: usize = 96_000;
const FLUSH_EVERY: Duration = Duration::from_secs(1);
/// A to Z.
const SIDES: usize = 26;
/// The meters' floor, in dBFS.
const FLOOR_DB: f32 = -90.0;
/// How fast a held peak falls back.
const DECAY_DB_PER_SECOND: f32 = 30.0;
/// Below this peak for `QUIET_SECONDS`, a recording's input is likely a turntable on a line input.
const QUIET_PEAK: f32 = 0.01;
const QUIET_SECONDS: u64 = 10;
/// Above this, a peak may clip once the chain or a louder click adds to it.
const HOT_DB: f32 = -3.0;
/// Music peaking below this throws away the converter's resolution.
const LOW_DB: f32 = -30.0;
/// Below this, the input carries no sound to judge its level by.
const SOUND_DB: f32 = -50.0;
/// The sound a `LevelAdvice` is judged on.
const ADVICE_SECONDS: usize = 10;
/// How much of a track its fingerprint hears.
const FINGERPRINT_SECONDS: u64 = 120;
/// A catalogue's cover, which a photo's never replaces.
const CATALOGUE_COVER: &str = "cover.jpg";
/// The best candidates whose Discogs release is fetched for its barcode and runouts: Discogs allows 25 requests a
/// minute without an account.
const DETAILED: usize = 3;
/// What the host's sound classifier works at; the take is decimated to the nearest rate above it.
const ANALYSIS_RATE: u32 = 16_000;
/// How much sound waits for the host's classifier at most.
const ANALYSIS_SECONDS: usize = 10;
/// How often, in seconds of a recording, its tracks are found anew.
const RESPLIT_SECONDS: usize = 5;
/// What an armed recording keeps of what it heard before the record started.
const PRE_ROLL_SECONDS: usize = 10;
/// Seconds of a recording the classifier's probabilities may lag behind before its levels decide when it stops.
const MUSIC_LAG_SECONDS: usize = 10;
/// How far above the floor heard while armed, the needle up, the level stays once the needle drops, and for how long:
/// its surface noise rises about 20 dB over the hum, a beat-only intro carries little above 150 Hz, and a pop or a
/// knock on the turntable is shorter.
const START_ABOVE_DB: f32 = 12.0;
const START_LEVELS: u32 = LEVELS_PER_SECOND;
/// Armed this long with nine levels in ten over `SILENCE_DB`, the needle was already playing: the take starts at once.
const PLAYING_LEVELS: usize = 2 * LEVELS_PER_SECOND as usize;
/// Armed this long at or below `NO_SIGNAL_DB`, the input carries nothing: the wrong interface or pair.
const NO_SIGNAL_DB: f32 = -90.0;
const NO_SIGNAL_LEVELS: u32 = 3 * LEVELS_PER_SECOND;

pub struct Ripper {
    capture: Arc<dyn Capture>,
    store: Arc<dyn Store>,
    /// Searched in this order, their candidates interleaved.
    catalogs: Vec<Arc<dyn Catalog>>,
    /// The catalogues searches go to, all at first.
    sources: Mutex<Vec<Source>>,
    /// The album as it was before a release was applied to it.
    before_release: Mutex<Option<Album>>,
    fingerprints: Option<Arc<dyn Fingerprints>>,
    playback: Option<Arc<dyn Playback>>,
    collection: Option<Arc<dyn Collection>>,
    recording: Mutex<Option<Recording>>,
    playing: Mutex<Option<Playing>>,
    gains: Arc<Gains>,
    acoustid_key: Mutex<Option<String>>,
    /// Whether a recording's input is played on the output as it comes.
    monitor: Arc<AtomicBool>,
    /// Seconds of silence after music that end a recording, 0 for never.
    stop_after_silence: AtomicU32,
    /// The rate recordings are asked at, 0 for the input's best.
    sample_rate: AtomicU32,
    /// Whether a recording waits for the record to start.
    auto_start: AtomicBool,
    /// Whether names read off the photos are cleaned, as `names::clean` does.
    clean_names: AtomicBool,
    /// Held while the album is read then saved by a photo's reading or a recording's side, lest one save drop what
    /// the other added: an armed recording begins its side while a label photographed meanwhile is read.
    edits: Arc<Mutex<()>>,
    /// Each album's running or last export, by the id it was asked by.
    exporting: Mutex<HashMap<String, Exporting>>,
}

struct Exporting {
    started: Instant,
    running: bool,
    frames: Vec<u64>,
    done: Vec<f32>,
}

/// How far an export is, polled while it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportProgress {
    /// Each track's share done, 0 to 1, in the album's order.
    pub tracks: Vec<f32>,
    /// None until some of it is done.
    pub seconds_left: Option<f64>,
}

/// The share of a track's export taken by measuring it, the rest by processing and encoding it.
const MEASURING: f32 = 0.1;

/// What a recording screen shows, polled a few times a second.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub recording: bool,
    /// Waiting for the record to start: the meters run, nothing is written yet.
    pub armed: bool,
    /// Armed, the input stayed at digital silence for the last few seconds: the wrong interface or pair.
    pub no_signal: bool,
    pub rate: u32,
    pub frames: u64,
    /// Each channel's peak in dBFS, held and falling back as meters do.
    pub left_db: f32,
    pub right_db: f32,
    pub dropped: u64,
    pub errors: u64,
    /// The peak stayed below −40 dBFS for the last `QUIET_SECONDS`.
    pub quiet: bool,
    /// What the input's gain should be set to, from its last `ADVICE_SECONDS` of sound: none until it says.
    pub level_advice: Option<LevelAdvice>,
    /// Why the recording ended by itself: its side is saved, `stop` returns it.
    pub stop_reason: Option<StopReason>,
    /// The tracks recorded so far, found anew every few seconds and named after the album's tracklist: the last
    /// is still playing, and a cut stays provisional until the side is stopped. Each is analysed once over.
    pub tracks: Vec<Track>,
}

/// How the input's gain suits the record: its music should peak around −12 dBFS, between −18 and −6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelAdvice {
    /// A peak over `HOT_DB`: a click louder than the music could clip.
    Hot,
    /// The sound peaks between `LOW_DB` and `HOT_DB`.
    Good,
    /// Recording, and the sound stayed below `LOW_DB`.
    Low,
}

/// What ended a recording by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    /// Its music was followed by the silence the user set.
    Silence,
    /// The needle reached the run-out groove and looped in it.
    LockedGroove,
    /// The input went away.
    Unplugged,
    /// The imported file is all written.
    EndOfFile,
}

struct Recording {
    album: String,
    rate: u32,
    shared: Arc<Shared>,
    writer: JoinHandle<Result<Album>>,
    /// The meters as of the last poll.
    held: [f32; 2],
    polled: Instant,
}

impl Recording {
    fn close(self) -> Result<Album> {
        self.shared.stop.store(true, Ordering::Release);
        (self.writer.join()).map_err(|_| anyhow!("the take's writer panicked"))?
    }
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    frames: AtomicU64,
    /// f32 bits: for positive floats their order is the integers'.
    peaks: [AtomicU32; 2],
    /// The loudest samples of the input's last levels, for its `LevelAdvice`.
    heard: Mutex<Heard>,
    /// Frames written when the peak last reached `QUIET_PEAK`.
    loud: AtomicU64,
    stop_reason: OnceLock<StopReason>,
    /// Waiting for the record to start.
    armed: AtomicBool,
    /// Asked to start the take now.
    begin: AtomicBool,
    /// Armed on an input at digital silence.
    no_signal: AtomicBool,
    /// Frames of the take readable from the store.
    flushed: AtomicU64,
    /// The take is written: its tracks are found whole, no longer as it goes.
    written: AtomicBool,
    /// The tracks recorded so far, as last found.
    live: Mutex<Vec<Track>>,
    glitches: Arc<Glitches>,
    /// What the host's classifier has yet to take.
    analysis: Mutex<Analysis>,
    /// The ripper's `edits`.
    edits: Arc<Mutex<()>>,
    /// The probability of music in each second, as the host's classifier pushes it.
    music: Mutex<Vec<f32>>,
    /// What the host told of the input, for the log.
    notes: Mutex<Vec<String>>,
}

/// The take's sound for the host's sound classifier: mono, near `ANALYSIS_RATE`, from its frame `start` at `rate`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Analysis {
    pub rate: u32,
    pub start: u64,
    pub samples: Vec<f32>,
}

/// Averages a take's frames into the mono, decimated sound its analysis takes.
struct Mono {
    factor: usize,
    sum: f32,
    count: usize,
}

impl Mono {
    fn push(&mut self, frames: &[[f32; 2]], analysis: &Mutex<Analysis>) {
        let mut samples = Vec::with_capacity(frames.len() / self.factor + 1);
        for [l, r] in frames {
            self.sum += l + r;
            self.count += 1;
            if self.count == self.factor {
                samples.push(self.sum / (2 * self.factor) as f32);
                (self.sum, self.count) = (0.0, 0);
            }
        }
        let mut analysis = analysis.lock().unwrap();
        analysis.samples.extend(samples);
        // Never taken on hosts without a classifier: the oldest are dropped.
        let excess =
            (analysis.samples.len()).saturating_sub(ANALYSIS_SECONDS * analysis.rate as usize);
        analysis.samples.drain(..excess);
        analysis.start += excess as u64;
    }
}

impl Ripper {
    /// Makes whole again the sides left by an app killed while recording them.
    pub fn new(
        capture: Arc<dyn Capture>,
        store: Arc<dyn Store>,
        catalogs: Vec<Arc<dyn Catalog>>,
        fingerprints: Option<Arc<dyn Fingerprints>>,
    ) -> Result<Self> {
        for mut album in store.albums()? {
            let mut recovered = false;
            for side in album.sides.iter_mut().filter(|s| s.frames == 0) {
                // A take too damaged to read is left for the user to delete: it must not keep the app from starting.
                let (Ok(frames), Ok(levels)) = (
                    store.take_frames(&album.id, &side.file),
                    store.levels(&album.id, &side.file),
                ) else {
                    continue;
                };
                side.frames = frames;
                side.tracks = split::tracks(
                    &levels,
                    levels::window(side.rate),
                    side.frames,
                    None,
                    &side.music,
                );
                recovered |= side.frames > 0;
            }
            // A failed save (a full disk) leaves the side at zero frames on disk, so the next start recovers it again.
            if recovered {
                let _ = store.save(&album);
            }
        }
        Ok(Self {
            capture,
            store,
            sources: Mutex::new(catalogs.iter().map(|c| c.source()).collect()),
            before_release: Mutex::new(None),
            catalogs,
            fingerprints,
            playback: None,
            collection: None,
            recording: Mutex::new(None),
            playing: Mutex::new(None),
            gains: Arc::default(),
            acoustid_key: Mutex::new(None),
            monitor: Arc::default(),
            stop_after_silence: AtomicU32::new(20),
            sample_rate: AtomicU32::new(48_000),
            auto_start: AtomicBool::new(false),
            clean_names: AtomicBool::new(true),
            edits: Arc::default(),
            exporting: Mutex::default(),
        })
    }

    /// Plays a recording's input on the output as it comes, to listen with headphones; at once when recording.
    pub fn set_monitor(&self, on: bool) {
        self.monitor.store(on, Ordering::Relaxed);
    }

    /// The seconds of silence after music that end the next recording, 0 for never.
    pub fn set_stop_after_silence(&self, seconds: u32) {
        self.stop_after_silence.store(seconds, Ordering::Relaxed);
    }

    /// The rate the next recording is asked at, 0 for the input's best up to 96 kHz: an input without it records at
    /// the nearest it has, which `Status` gives.
    pub fn set_sample_rate(&self, hz: u32) {
        self.sample_rate.store(hz, Ordering::Relaxed);
    }

    /// Whether the next recording waits for the record to start: its input open, nothing is written until the level
    /// stays 12 dB above the floor heard while armed for a second, or the host's classifier surely hears music for
    /// two, or at once when the needle was already playing; the take then starts with the `PRE_ROLL_SECONDS` before.
    pub fn set_auto_start(&self, on: bool) {
        self.auto_start.store(on, Ordering::Relaxed);
    }

    /// Whether the names photos are read with are cleaned before they fill the album.
    pub fn set_clean_names(&self, on: bool) {
        self.clean_names.store(on, Ordering::Relaxed);
    }

    pub fn with_playback(self, playback: Arc<dyn Playback>) -> Self {
        Self {
            playback: Some(playback),
            ..self
        }
    }

    pub fn with_collection(self, collection: Arc<dyn Collection>) -> Self {
        Self {
            collection: Some(collection),
            ..self
        }
    }

    /// The user's AcoustID key, which fingerprint submissions are made with.
    pub fn set_acoustid_key(&self, key: Option<String>) {
        *self.acoustid_key.lock().unwrap() = key;
    }

    pub fn acoustid_key(&self) -> Option<String> {
        self.acoustid_key.lock().unwrap().clone()
    }

    pub fn inputs(&self) -> Result<Vec<Input>> {
        self.capture.inputs()
    }

    /// Newest first.
    pub fn albums(&self) -> Result<Vec<Album>> {
        let mut albums = self.store.albums()?;
        albums.sort_by(|a, b| b.id.cmp(&a.id));
        Ok(albums)
    }

    pub fn create_album(&self) -> Result<Album> {
        let millis = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
        let album = Album {
            id: millis.to_string(),
            ..Album::default()
        };
        self.store.save(&album)?;
        Ok(album)
    }

    /// What the user typed into `field`, which photos and releases then leave alone, unless it is emptied.
    pub fn set_field(&self, id: &str, field: Field, value: String) -> Result<Album> {
        let mut album = self.store.album(id)?;
        album.typed.retain(|&f| f != field);
        if !value.trim().is_empty() {
            album.typed.push(field);
        }
        *album.field_mut(field) = value;
        self.store.save(&album)?;
        Ok(album)
    }

    /// The catalogues searches go to.
    pub fn set_sources(&self, sources: Vec<Source>) {
        *self.sources.lock().unwrap() = sources;
    }

    /// Adds photos to the album and fills it from what all its photos show, as `apply_reading` does.
    pub fn apply_photos(&self, album: &str, photos: Vec<Photo>) -> Result<Album> {
        let _edit = self.edits.lock().unwrap();
        let mut album = self.store.album(album)?;
        album.photos.extend(photos);
        let reading = photo::read(&album.photos);
        self.read_into(album, reading)
    }

    /// Keeps a photo with its JPEG, and fills the album from what all its photos show, as `apply_photos` does.
    pub fn add_photo(&self, album: &str, mut photo: Photo, jpeg: &[u8]) -> Result<Album> {
        let _edit = self.edits.lock().unwrap();
        let mut album = self.store.album(album)?;
        let file = (1..)
            .map(|n| format!("photo-{n}.jpg"))
            .find(|f| album.photos.iter().all(|p| p.file.as_ref() != Some(f)))
            .unwrap();
        self.store.save_image(&album.id, &file, jpeg)?;
        photo.file = Some(file);
        album.photos.push(photo);
        let reading = photo::read(&album.photos);
        self.read_into(album, reading)
    }

    /// What photo `index` shows, as the user corrects it: the album is filled anew from its photos. A photo no longer
    /// of a label loses its label's crop.
    pub fn set_photo_kind(&self, album: &str, index: usize, kind: PhotoKind) -> Result<Album> {
        let _edit = self.edits.lock().unwrap();
        let mut album = self.store.album(album)?;
        let photo = album.photos.get_mut(index).context("no such photo")?;
        let crop = (photo.crop).take_if(|_| !matches!(kind, PhotoKind::Label { .. }));
        photo.kind = kind;
        let reading = photo::read(&album.photos);
        let album = self.read_into(album, reading)?;
        if let Some(crop) = crop {
            self.store.remove_image(&album.id, &crop)?;
        }
        Ok(album)
    }

    /// Keeps `jpeg`, label photo `index` cropped to its label, to show instead of the photo. Its text is still read
    /// off the photo, which reads as much.
    pub fn photo_crop(&self, album: &str, index: usize, jpeg: &[u8]) -> Result<Album> {
        let _edit = self.edits.lock().unwrap();
        let mut album = self.store.album(album)?;
        let photo = album.photos.get_mut(index).context("no such photo")?;
        ensure!(
            matches!(photo.kind, PhotoKind::Label { .. }),
            "photo {index} is not a label"
        );
        let file = (photo.file.as_deref()).with_context(|| format!("photo {index} has no file"))?;
        let crop = format!("{}-label.jpg", file.trim_end_matches(".jpg"));
        self.store.save_image(&album.id, &crop, jpeg)?;
        photo.crop = Some(crop);
        self.store.save(&album)?;
        Ok(album)
    }

    /// Drops photo `index` with its JPEG, and fills the album anew from the photos left. A front's cover goes with it,
    /// unless a catalogue's is.
    pub fn delete_photo(&self, album: &str, index: usize) -> Result<Album> {
        let _edit = self.edits.lock().unwrap();
        let mut album = self.store.album(album)?;
        ensure!(index < album.photos.len(), "no such photo");
        let removed = album.photos.remove(index);
        let cover = (album.cover)
            .take_if(|c| removed.kind == PhotoKind::Front && c.as_str() != CATALOGUE_COVER);
        let reading = photo::read(&album.photos);
        let album = self.read_into(album, reading)?;
        for file in removed.file.iter().chain(&removed.crop).chain(&cover) {
            self.store.remove_image(&album.id, file)?;
        }
        Ok(album)
    }

    /// Whether the album's tracklist places tracks on the side recorded next: its label is then not needed.
    pub fn next_side_listed(&self, album: &str) -> Result<bool> {
        let album = self.store.album(album)?;
        let letter = side_name(album.sides.len());
        Ok((tracklist(&album).iter()).any(|t| side_letter(&t.position) == Some(letter.clone())))
    }

    /// Makes `jpeg`, the sleeve's front cropped out of photo `index`, the album's cover, unless a catalogue's is.
    pub fn photo_cover(&self, album: &str, index: usize, jpeg: &[u8]) -> Result<Album> {
        let mut album = self.store.album(album)?;
        let photo = album.photos.get(index).context("no such photo")?;
        ensure!(
            photo.kind == PhotoKind::Front,
            "photo {index} is not the sleeve's front"
        );
        if album.cover.as_deref() == Some(CATALOGUE_COVER) {
            return Ok(album);
        }
        // Named after its photo, for views showing the previous cover to see it changed.
        let file = format!("front-{index}.jpg");
        self.store.save_image(&album.id, &file, jpeg)?;
        album.cover = Some(file);
        self.store.save(&album)?;
        Ok(album)
    }

    /// Fills the album from a reading of its photos: a field is filled when the user typed nothing into it and it
    /// holds nothing but what the last reading gave. The tracklist names the sides whose tracks are all untitled or
    /// titled as the last reading named them, of a record no release named yet.
    pub fn apply_reading(&self, album: &str, reading: Reading) -> Result<Album> {
        let _edit = self.edits.lock().unwrap();
        let album = self.store.album(album)?;
        self.read_into(album, reading)
    }

    fn read_into(&self, mut album: Album, mut reading: Reading) -> Result<Album> {
        if self.clean_names.load(Ordering::Relaxed) {
            reading = names::clean(reading);
        }
        let before = std::mem::take(&mut album.reading);
        for field in Field::ALL {
            let value = reading.field(field);
            if value.is_empty() {
                // Still what the album holds from the photos, for the next reading to replace.
                *reading.field_mut(field) = before.field(field).to_string();
            } else if !album.typed.contains(&field)
                && ["", before.field(field)].contains(&album.field(field))
            {
                *album.field_mut(field) = value.to_string();
            }
        }
        for (held, value, was) in [
            (&mut album.remixer, &mut reading.remixer, &before.remixer),
            (&mut album.producer, &mut reading.producer, &before.producer),
            (
                &mut album.copyright,
                &mut reading.copyright,
                &before.copyright,
            ),
        ] {
            if value.is_empty() {
                value.clone_from(was);
            } else if ["", was.as_str()].contains(&held.as_str()) {
                held.clone_from(value);
            }
        }
        if reading.tracks.is_empty() {
            reading.tracks = before.tracks.clone();
        }
        if album.discogs_id.is_none() && album.musicbrainz_id.is_none() {
            self.name_tracks(&mut album, &reading.tracks, Some(&before.tracks))?;
        }
        album.reading = reading;
        album.runout = photo::runout(&album.photos);
        self.store.save(&album)?;
        Ok(album)
    }

    /// The album's releases, searched as `names::queries_from_photos` says, best match first; when that finds none,
    /// those holding the first track of its first side, or else of its next one, found by their sound.
    pub fn search_album(&self, album: &str) -> Result<Vec<Candidate>> {
        let album = self.store.album(album)?;
        let queries = names::queries_from_photos(&album);
        let found = if queries.is_empty() {
            Vec::new()
        } else {
            self.search(&queries)?
        };
        if !found.is_empty() {
            return Ok(self.ranked(&album, found));
        }
        if self.fingerprints.is_none() {
            return Ok(Vec::new());
        }
        for side in album.sides.iter().filter(|s| !s.tracks.is_empty()).take(2) {
            let found = self.heard(&album, side, &side.tracks[0])?;
            if !found.is_empty() {
                return Ok(found);
            }
        }
        Ok(Vec::new())
    }

    /// The candidates best matching the album first: the best few on Discogs are fetched whole for their barcode and
    /// runouts when the album has some to compare with.
    fn ranked(&self, album: &Album, mut candidates: Vec<Candidate>) -> Vec<Candidate> {
        pressing::rank(album, &mut candidates);
        let discogs = self.catalogs.iter().find(|c| c.source() == Source::Discogs);
        let Some(discogs) =
            discogs.filter(|_| !album.runout.is_empty() || !album.barcode.is_empty())
        else {
            return candidates;
        };
        threads::scope(|scope| {
            let best = candidates
                .iter_mut()
                .filter(|c| c.source == Source::Discogs);
            for candidate in best.take(DETAILED) {
                scope.spawn(move || {
                    // Its details only sharpen its rank: without them it is ranked on what the search gave.
                    if let Ok(release) = discogs.release(&candidate.id) {
                        candidate.barcode = release.barcode;
                        candidate.runouts = release.runouts;
                    }
                });
            }
        });
        pressing::rank(album, &mut candidates);
        candidates
    }

    /// Values the catalogues know for `field` that hold `typed`, as the user types it.
    pub fn suggest(&self, field: Field, typed: &str) -> Result<Vec<String>> {
        let mut criteria = Criteria::default();
        *match field {
            Field::Artist => &mut criteria.artist,
            Field::Title => &mut criteria.title,
            Field::Year => &mut criteria.year,
            Field::Label => &mut criteria.label,
            Field::CatalogueNumber => &mut criteria.catalogue_number,
            Field::Barcode => &mut criteria.barcode,
        } = Some(typed.to_string());
        let typed = typed.to_lowercase();
        let mut suggestions = Vec::new();
        for candidate in self.search(&[criteria])? {
            let value = match field {
                Field::Artist => candidate.artist,
                Field::Title => candidate.title,
                Field::Year => candidate.year,
                Field::Label => candidate.label,
                Field::CatalogueNumber => candidate.catalogue_number,
                Field::Barcode => candidate.barcode,
            };
            if value.to_lowercase().contains(&typed)
                && !suggestions.contains(&value)
                && suggestions.len() < photo::SUGGESTIONS
            {
                suggestions.push(value);
            }
        }
        Ok(suggestions)
    }

    pub fn set_track_title(
        &self,
        id: &str,
        side: usize,
        track: usize,
        title: String,
    ) -> Result<Album> {
        self.edit(id, side, |_, _, side| {
            side.tracks.get_mut(track).context("no such track")?.title = title;
            Ok(())
        })
    }

    pub fn delete_album(&self, id: &str) -> Result<()> {
        self.ensure_not_recording(id)?;
        self.store.delete(id)
    }

    /// Records a new side of `album` from the stereo pair `pair` of `input`, the system's default when `None`.
    pub fn start(&self, album: &str, input: Option<&str>, pair: usize) -> Result<()> {
        let auto_start = self.auto_start.load(Ordering::Relaxed);
        self.open(album, input, pair, auto_start.then_some(true), None)
    }

    /// Writes `audio` as a new side of `album`, as fast as it decodes, its levels and tracks found as a recording's:
    /// it ends as `StopReason::EndOfFile`, and `stop` cancels it as it ends a recording. Never resampled, a file
    /// above `MAX_RATE` is refused.
    pub fn import_side(&self, album: &str, audio: Audio) -> Result<()> {
        ensure!(
            audio.rate <= MAX_RATE,
            "the file is at {} Hz, above the {MAX_RATE} Hz takes are kept at: convert it to {MAX_RATE} Hz first",
            audio.rate
        );
        self.open(album, None, 0, None, Some(audio))
    }

    /// Opens the input as `start` does, armed but waiting for `begin` rather than the record: its meters run and it is
    /// listened to.
    pub fn listen(&self, album: &str, input: Option<&str>, pair: usize) -> Result<()> {
        self.open(album, input, pair, Some(false), None)
    }

    /// Starts the take of an open input now: an armed recording's with the `PRE_ROLL_SECONDS` before, a listened
    /// one's without.
    pub fn begin(&self) {
        if let Some(r) = self.recording.lock().unwrap().as_ref() {
            r.shared.begin.store(true, Ordering::Release);
        }
    }

    /// Opens the input for a new side, `armed` to wait for the record when `Some(true)`, for `begin` when
    /// `Some(false)`; takes `audio` rather than the input when given.
    fn open(
        &self,
        album: &str,
        input: Option<&str>,
        pair: usize,
        armed: Option<bool>,
        audio: Option<Audio>,
    ) -> Result<()> {
        let mut recording = self.recording.lock().unwrap();
        self.stop_playback()?;
        if let Some(ended) = recording.take_if(|r| r.writer.is_finished()) {
            // Ended by a failure or its silence, which no `stop` came for: its side is saved already, its failure
            // returned here.
            ended.close().context("the last take failed")?;
        }
        ensure!(recording.is_none(), "already recording");
        let record = self.store.album(album)?;
        let file = (0..SIDES)
            .map(|i| format!("side-{}", side_name(i).to_lowercase()))
            // Beside its levels and log, named after its stem: the stem of a WAV take recorded before #82 is taken.
            .find(|stem| {
                record
                    .sides
                    .iter()
                    .all(|s| s.file.split('.').next() != Some(stem.as_str()))
            })
            .map(|stem| format!("{stem}.flac"))
            .with_context(|| format!("a record has at most {SIDES} sides"))?;

        let (producer, consumer) = RingBuffer::new(BUFFER_FRAMES);
        let shared = Arc::new(Shared {
            edits: Arc::clone(&self.edits),
            ..Shared::default()
        });
        let rate = self.sample_rate.load(Ordering::Relaxed);
        let (opened, import) = match audio {
            Some(audio) => (
                Opened {
                    rate: audio.rate,
                    stream: Box::new(()),
                },
                Some((audio.pcm, producer)),
            ),
            None => (
                self.capture.open(
                    input,
                    pair,
                    (rate > 0).then_some(rate),
                    producer,
                    Arc::clone(&self.monitor),
                    Arc::clone(&shared.glitches),
                )?,
                None,
            ),
        };
        let factor = (opened.rate / ANALYSIS_RATE).max(1);
        shared.analysis.lock().unwrap().rate = opened.rate / factor;
        let state = match armed {
            Some(auto) => State::Armed(Armed::new(opened.rate, auto)),
            None => State::Recording(Recorded::begin(
                &self.store,
                album,
                &file,
                opened.rate,
                0,
                &shared,
            )?),
        };
        shared
            .armed
            .store(matches!(state, State::Armed(_)), Ordering::Release);
        let writer = Writer {
            stream: Some(opened.stream),
            frames: consumer,
            state,
            store: Arc::clone(&self.store),
            album: album.to_string(),
            file,
            rate: opened.rate,
            mono: Mono {
                factor: factor as usize,
                sum: 0.0,
                count: 0,
            },
            // A file plays to its end, past its silences and run-out groove.
            stop_after_silence: match import {
                Some(_) => None,
                None => Some(self.stop_after_silence.load(Ordering::Relaxed)),
            },
            import,
            shared: Arc::clone(&shared),
            log: Log::new(opened.rate),
        };
        *recording = Some(Recording {
            album: album.to_string(),
            rate: opened.rate,
            shared,
            writer: threads::spawn(move || writer.run()),
            held: [FLOOR_DB; 2],
            polled: Instant::now(),
        });
        Ok(())
    }

    pub fn status(&self) -> Status {
        let mut recording = self.recording.lock().unwrap();
        let Some(r) = recording.as_mut() else {
            return Status {
                left_db: FLOOR_DB,
                right_db: FLOOR_DB,
                ..Status::default()
            };
        };
        let fallen = DECAY_DB_PER_SECOND * r.polled.elapsed().as_secs_f32();
        r.polled = Instant::now();
        for (held, peak) in r.held.iter_mut().zip(&r.shared.peaks) {
            let db = 20.0 * f32::from_bits(peak.swap(0, Ordering::Relaxed)).log10();
            *held = db.max(*held - fallen).max(FLOOR_DB);
        }
        let [left_db, right_db] = r.held;
        let frames = r.shared.frames.load(Ordering::Acquire);
        let loud = r.shared.loud.load(Ordering::Relaxed);
        Status {
            // Its writer ends early only on an error, which `stop` returns, or on its silence.
            recording: !r.writer.is_finished(),
            stop_reason: r.shared.stop_reason.get().copied(),
            armed: r.shared.armed.load(Ordering::Acquire),
            no_signal: r.shared.armed.load(Ordering::Acquire)
                && r.shared.no_signal.load(Ordering::Relaxed),
            tracks: r.shared.live.lock().unwrap().clone(),
            rate: r.rate,
            frames,
            left_db,
            right_db,
            dropped: r.shared.glitches.dropped.load(Ordering::Relaxed),
            errors: r.shared.glitches.errors.load(Ordering::Relaxed),
            quiet: frames.saturating_sub(loud) >= QUIET_SECONDS * u64::from(r.rate),
            level_advice: (r.shared.heard.lock().unwrap())
                .advice(r.shared.armed.load(Ordering::Acquire)),
        }
    }

    /// The recording's sound since last taken, for the host's sound classifier: none when not recording.
    pub fn analysis(&self) -> Analysis {
        let recording = self.recording.lock().unwrap();
        let Some(r) = recording.as_ref() else {
            return Analysis::default();
        };
        let mut analysis = r.shared.analysis.lock().unwrap();
        let samples = std::mem::take(&mut analysis.samples);
        let taken = Analysis {
            samples,
            ..*analysis
        };
        analysis.start += taken.samples.len() as u64;
        taken
    }

    /// The probability of music around `seconds` into the recording, by the host's sound classifier: once it
    /// pushes them, they rather than the levels end the recording on its silence, and confirm its gaps.
    pub fn push_music(&self, seconds: f64, probability: f32) {
        let recording = self.recording.lock().unwrap();
        // A classifier lagging behind a stopped recording pushes into none.
        let Some(r) = recording.as_ref() else {
            return;
        };
        let mut music = r.shared.music.lock().unwrap();
        let second = seconds as usize;
        if second >= music.len() {
            music.resize(second + 1, probability);
        }
        music[second] = probability;
    }

    /// Keeps `note` in the recording's log at the second the input has reached, such as a gap the system made in it.
    pub fn note(&self, note: &str) {
        if let Some(r) = self.recording.lock().unwrap().as_ref() {
            r.shared.notes.lock().unwrap().push(note.to_string());
        }
    }

    /// The input went away, as the host found: the recording ends on the frames it gave, as `StopReason::Unplugged`.
    pub fn unplugged(&self) {
        if let Some(r) = self.recording.lock().unwrap().as_ref() {
            (r.shared.glitches.unplugged).store(true, Ordering::Release);
        }
    }

    /// Ends the recording: its side is split into tracks. Should the take's writer have failed, the side is kept
    /// as far as it was written, and the failure returned.
    pub fn stop(&self) -> Result<Album> {
        let r = (self.recording.lock().unwrap().take()).context("not recording")?;
        r.close()
    }

    /// Closes the input of an armed or listened recording, none open being no failure: a take started meanwhile is
    /// saved as `stop` saves it.
    pub fn disarm(&self) -> Result<()> {
        let recording = self.recording.lock().unwrap().take();
        recording.map_or(Ok(()), |r| r.close().map(drop))
    }

    /// Plays side `side` from frame `from`, through its tracks' sound when `processed`, only what its declick removes
    /// when `clicks` too: switching between them is playing again from the playhead.
    pub fn play(
        &self,
        album: &str,
        side: usize,
        from: u64,
        processed: bool,
        clicks: bool,
    ) -> Result<()> {
        let playback = self.playback.as_ref().context("no audio output")?;
        let recording = self.recording.lock().unwrap();
        ensure!(
            recording.as_ref().is_none_or(|r| r.writer.is_finished()),
            "a side is being recorded"
        );
        self.stop_playback()?;
        let album = self.store.album(album)?;
        let rate = album.sides.get(side).context("no such side")?.rate;
        let (producer, consumer) = RingBuffer::new(PLAY_BUFFER_FRAMES);
        let played = Arc::default();
        let opened = playback.open(rate, consumer, Arc::clone(&played))?;
        let feed = Feed {
            store: Arc::clone(&self.store),
            album,
            side,
            from,
            processed,
            clicks,
            gains: Arc::clone(&self.gains),
        };
        *self.playing.lock().unwrap() =
            Some(feed.start(producer, played, opened.stream, opened.rate));
        Ok(())
    }

    /// Stops playing, the playhead left where it was.
    pub fn pause(&self) -> Result<()> {
        match self.playing.lock().unwrap().as_mut() {
            Some(playing) => playing.pause(),
            None => Ok(()),
        }
    }

    pub fn stop_playback(&self) -> Result<()> {
        match self.playing.lock().unwrap().take() {
            Some(mut playing) => playing.pause(),
            None => Ok(()),
        }
    }

    /// `None` when stopped.
    pub fn position(&self) -> Option<Playhead> {
        self.playing.lock().unwrap().as_ref().map(Playing::playhead)
    }

    /// Track `track` of side `side` as a WAV file from byte `offset`, as the music player streams it.
    pub fn track_wav(
        &self,
        album: &str,
        side: usize,
        track: usize,
        offset: u64,
    ) -> Result<TrackWav> {
        let album = self.store.album(album)?;
        TrackWav::new(
            Arc::clone(&self.store),
            &album,
            (side, track),
            offset,
            &self.gains,
        )
    }

    /// Waits for the album's normalising gain, measured once: measured ahead, its tracks play normalised from
    /// their first frame.
    pub fn measure_gain(&self, album: &str) -> Result<()> {
        let album = self.store.album(album)?;
        let gain = album_gain(&self.store, &album, &self.gains);
        (gain.wait().clone())
            .map(drop)
            .map_err(anyhow::Error::msg)
            .context("the album's gain could not be measured")
    }

    /// The album's sound, or a track's own when `track` is `(side, track)`: `None` brings back the default, or
    /// the album's for a track.
    pub fn set_sound(
        &self,
        album: &str,
        track: Option<(usize, usize)>,
        sound: Option<Sound>,
    ) -> Result<Album> {
        let mut album = self.store.album(album)?;
        match track {
            None => album.sound = sound.unwrap_or_default(),
            Some((side, track)) => {
                (album.sides.get_mut(side))
                    .and_then(|s| s.tracks.get_mut(track))
                    .context("no such track")?
                    .sound = sound
            }
        }
        self.store.save(&album)?;
        Ok(album)
    }

    pub fn delete_side(&self, album: &str, side: usize) -> Result<Album> {
        self.ensure_not_recording(album)?;
        let mut album = self.store.album(album)?;
        ensure!(side < album.sides.len(), "no side {side}");
        let removed = album.sides.remove(side);
        self.store.save(&album)?;
        self.store.remove_take(&album.id, &removed.file)?;
        Ok(album)
    }

    /// The loudest peaks of frames `from..to` of the side in `buckets` slices, to draw it: a level per 50 ms at
    /// most, which a deep zoom repeats.
    pub fn overview(
        &self,
        album: &str,
        side: usize,
        from: u64,
        to: u64,
        buckets: usize,
    ) -> Result<Vec<f32>> {
        let album = self.store.album(album)?;
        let side = album.sides.get(side).context("no such side")?;
        let levels = self.store.levels(&album.id, &side.file)?;
        let window = levels::window(side.rate);
        let level = |frame: u64| ((frame / window) as usize).min(levels.len());
        Ok(levels::overview(
            &levels[level(from)..level(to).max(level(from))],
            buckets,
        ))
    }

    /// Where a handle dropped at `frame` lands: the quietest point within three seconds, just before the nearest
    /// beat, or `frame`.
    pub fn snap(&self, album: &str, side: usize, frame: u64, mode: SnapMode) -> Result<u64> {
        let album = self.store.album(album)?;
        let side = album.sides.get(side).context("no such side")?;
        Ok(match mode {
            SnapMode::Silence => {
                let levels = self.store.levels(&album.id, &side.file)?;
                levels::quietest(&levels, levels::window(side.rate), frame).min(side.frames)
            }
            SnapMode::Beat => side.beat_near(frame),
            SnapMode::Off => frame,
        })
    }

    /// Splits the side anew at its silences, into `count` tracks when known: titles are lost.
    pub fn resplit(&self, album: &str, side: usize, count: Option<usize>) -> Result<Album> {
        self.edit(album, side, |store, id, side| {
            let levels = store.levels(id, &side.file)?;
            side.tracks = split::tracks(
                &levels,
                levels::window(side.rate),
                side.frames,
                count,
                &side.music,
            );
            Ok(())
        })
    }

    /// Splits the side anew as applying its release did, named after its tracklist; at its silences without one.
    pub fn auto_split(&self, album: &str, side: usize) -> Result<Album> {
        let record = self.store.album(album)?;
        ensure!(side < record.sides.len(), "no such side");
        let named = tracks_of_side(&record, side);
        self.edit(album, side, |store, id, side| {
            let levels = store.levels(id, &side.file)?;
            let window = levels::window(side.rate);
            side.tracks = side_tracks(&levels, window, side.frames, &side.music, &named);
            Ok(())
        })
    }

    /// Leaves the silence at each track's edges out of it, its cuts and titles kept.
    pub fn tighten(&self, album: &str, side: usize) -> Result<Album> {
        self.edit(album, side, |store, id, side| {
            let levels = store.levels(id, &side.file)?;
            split::tighten(&levels, levels::window(side.rate), &mut side.tracks);
            Ok(())
        })
    }

    pub fn split_at(&self, album: &str, side: usize, frame: u64) -> Result<Album> {
        self.edit(album, side, |_, _, side| side.split_at(frame))
    }

    pub fn merge_with_next(&self, album: &str, side: usize, track: usize) -> Result<Album> {
        self.edit(album, side, |_, _, side| side.merge_with_next(track))
    }

    pub fn move_cut(&self, album: &str, side: usize, cut: usize, frame: u64) -> Result<Album> {
        self.edit(album, side, |_, _, side| side.move_cut(cut, frame))
    }

    pub fn trim(
        &self,
        album: &str,
        side: usize,
        track: usize,
        start: Option<u64>,
        end: Option<u64>,
    ) -> Result<Album> {
        self.edit(album, side, |_, _, side| side.trim(track, start, end))
    }

    pub fn remove_track(&self, album: &str, side: usize, track: usize) -> Result<Album> {
        self.edit(album, side, |_, _, side| side.remove_track(track))
    }

    /// Encodes every track into the music folder, a few in parallel, each processed once as it is encoded, after all
    /// are measured as `loudness::measured` does: those normalised share the gain bringing the loudest one's peak to
    /// −1 dBFS, and each is tagged with its ReplayGain and the album's. Albums export at once, but an album exporting is refused another export.
    /// Once done, the album remembers what it exported.
    pub fn export(&self, album: &str) -> Result<Vec<Exported>> {
        let stored = self.store.album(album)?;
        let exports = stored.exports();
        {
            let mut exporting = self.exporting.lock().unwrap();
            ensure!(
                !exporting.get(album).is_some_and(|e| e.running),
                "the record is already being exported"
            );
            let export = Exporting {
                started: Instant::now(),
                running: true,
                frames: exports.iter().map(|e| e.end - e.start).collect(),
                done: vec![0.0; exports.len()],
            };
            exporting.insert(album.to_string(), export);
        }
        let done = |track: usize, share: f32| {
            self.exporting.lock().unwrap().get_mut(album).unwrap().done[track] = share;
        };
        let made_of = fingerprint(&exports);
        let exported = self.export_tracks(&stored, exports, &done);
        self.exporting
            .lock()
            .unwrap()
            .get_mut(album)
            .unwrap()
            .running = false;
        let exported = exported?;
        // Edits made while it ran are kept, and outdate it.
        let _edit = self.edits.lock().unwrap();
        let mut album = self.store.album(album)?;
        album.last_export = Some(LastExport {
            fingerprint: made_of,
            at: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
        });
        self.store.save(&album)?;
        Ok(exported)
    }

    fn export_tracks(
        &self,
        album: &Album,
        mut exports: Vec<Export>,
        done: &(dyn Fn(usize, f32) + Sync),
    ) -> Result<Vec<Exported>> {
        let rate = |file: &str| album.sides.iter().find(|s| s.file == file).unwrap().rate;
        let stop = AtomicBool::new(false);
        let measured = in_parallel(&exports, |track, e| {
            let range = e.start..e.end;
            let measured = loudness::measured(
                self.store.as_ref(),
                &album.id,
                &e.file,
                rate(&e.file),
                range,
                &e.sound,
                &stop,
            );
            done(track, MEASURING);
            measured
        })?;
        let measures = || exports.iter().zip(&measured);
        let peak = (measures().filter(|(e, _)| e.sound.normalise))
            .fold(0f32, |peak, (_, l)| peak.max(l.peak));
        let gains: Vec<_> = (exports.iter())
            .map(|e| {
                if e.sound.normalise {
                    normalising_gain(peak)
                } else {
                    1.0
                }
            })
            .collect();
        // Exported tracks are their measured sound times their gain, clamped to full scale.
        let exported = |l: &Loudness, gain: f32| {
            let db = 20.0 * f64::from(gain).log10();
            (l.lufs().map(|lufs| lufs + db), (l.peak * gain).min(1.0))
        };
        let album_lufs = loudness::integrated(
            (measured.iter().zip(&gains))
                .flat_map(|(l, &g)| l.windows().map(move |w| w * f64::from(g * g))),
        );
        let album_peak =
            (measured.iter().zip(&gains)).fold(0f32, |p, (l, &g)| p.max(exported(l, g).1));
        for ((e, l), &gain) in exports.iter_mut().zip(&measured).zip(&gains) {
            e.gain = gain;
            let (lufs, peak) = exported(l, gain);
            for (scope, lufs, peak) in [("TRACK", lufs, peak), ("ALBUM", album_lufs, album_peak)] {
                if let Some(lufs) = lufs {
                    let gain = loudness::REFERENCE_LUFS - lufs;
                    e.tags
                        .push((format!("REPLAYGAIN_{scope}_GAIN"), format!("{gain:.2} dB")));
                    e.tags
                        .push((format!("REPLAYGAIN_{scope}_PEAK"), format!("{peak:.6}")));
                }
            }
        }
        in_parallel(&exports, |track, e| {
            (self.store).export(&album.id, e, &mut |share| {
                done(track, MEASURING + (1.0 - MEASURING) * share);
            })
        })?;
        Ok(exports
            .into_iter()
            .map(|e| Exported {
                folder: e.folder,
                name: e.name,
            })
            .collect())
    }

    /// The album's running export's progress, or its last one's: none before any.
    pub fn export_progress(&self, album: &str) -> Option<ExportProgress> {
        let exporting = self.exporting.lock().unwrap();
        let exporting = exporting.get(album)?;
        let total: u64 = exporting.frames.iter().sum();
        let done = (exporting.frames.iter().zip(&exporting.done))
            .map(|(&frames, &done)| frames as f64 * f64::from(done))
            .sum::<f64>()
            / total.max(1) as f64;
        let elapsed = exporting.started.elapsed().as_secs_f64();
        Some(ExportProgress {
            tracks: exporting.done.clone(),
            seconds_left: (done > 0.0).then(|| elapsed * (1.0 - done) / done),
        })
    }

    /// Every track's tempo, key and tuning, in parallel, and each side's speed from them.
    pub fn analyse(&self, album: &str) -> Result<Album> {
        analyse_sides(self.store.as_ref(), album, None)
    }

    /// Every searched catalogue's candidates, interleaved: one failing hides the others' only when all fail. Each
    /// catalogue goes through `queries` in order and stops at the first finding anything.
    pub fn search(&self, queries: &[Criteria]) -> Result<Vec<Candidate>> {
        let sources = self.sources.lock().unwrap().clone();
        let first_found = |catalog: &Arc<dyn Catalog>| -> Result<Vec<Candidate>> {
            for criteria in queries {
                let found = catalog.search(criteria)?;
                if !found.is_empty() {
                    return Ok(found);
                }
            }
            Ok(Vec::new())
        };
        let results: Vec<_> = threads::scope(|scope| {
            let searches: Vec<_> = (self.catalogs.iter())
                .filter(|c| sources.contains(&c.source()))
                .map(|c| scope.spawn(move || first_found(c)))
                .collect();
            searches.into_iter().map(|s| s.join().unwrap()).collect()
        });
        let (found, failed): (Vec<_>, Vec<_>) = results.into_iter().partition(Result::is_ok);
        if found.is_empty()
            && let Some(failed) = failed.into_iter().next()
        {
            return failed;
        }
        let mut found: Vec<_> = found.into_iter().flatten().map(Vec::into_iter).collect();
        let mut candidates = Vec::new();
        loop {
            let before = candidates.len();
            for candidates_of in &mut found {
                candidates.extend(candidates_of.next());
            }
            if candidates.len() == before {
                return Ok(candidates);
            }
        }
    }

    /// The releases holding the track, found by its sound, best match first.
    pub fn identify_by_sound(
        &self,
        album: &str,
        side: usize,
        track: usize,
    ) -> Result<Vec<Candidate>> {
        let album = self.store.album(album)?;
        let side = album.sides.get(side).context("no such side")?;
        let track = side.tracks.get(track).context("no such track")?;
        self.heard(&album, side, track)
    }

    /// The releases holding the track, found by its sound, ranked and said to be.
    fn heard(&self, album: &Album, side: &Side, track: &Track) -> Result<Vec<Candidate>> {
        let fingerprints = self
            .fingerprints
            .as_ref()
            .context("no fingerprint service")?;
        let (mono, seconds) = self.fingerprint_sound(&album.id, side, track)?;
        let mut found = self.ranked(album, fingerprints.releases(&mono, seconds)?);
        for candidate in &mut found {
            candidate.reason = match candidate.reason.as_str() {
                "" => "found by sound".to_string(),
                matched => format!("found by sound; {matched}"),
            };
        }
        Ok(found)
    }

    /// Names the album and its tracks after a catalogue's release, but for the fields the user typed: a side whose
    /// track count differs from the release's is split anew. `undo` brings the album back as it was.
    pub fn apply_release(&self, album: &str, source: Source, id: &str) -> Result<Album> {
        let catalog = (self.catalogs.iter())
            .find(|c| c.source() == source)
            .with_context(|| format!("no {source:?} catalogue"))?;
        let mut release = catalog.release(id)?;
        self.borrow_lengths(source, &mut release);
        let mut album = self.store.album(album)?;
        *self.before_release.lock().unwrap() = Some(album.clone());
        for field in Field::ALL {
            let value = release.field(field);
            if !value.is_empty() && !album.typed.contains(&field) {
                *album.field_mut(field) = value.to_string();
            }
        }
        album.country = release.country;
        album.discs = release.discs;
        album.size = release.size;
        (album.discogs_id, album.musicbrainz_id) = match source {
            Source::Discogs => (Some(id.to_string()), release.musicbrainz_id),
            Source::MusicBrainz => (release.discogs_id, Some(id.to_string())),
        };
        self.name_tracks(&mut album, &release.tracks, None)?;
        album.tracklist = release.tracks;
        // Tracks are worth naming without a cover: the album then keeps the one it had, the user's photo maybe.
        if release.cover.is_some_and(|url| {
            (catalog.image(&url))
                .and_then(|jpeg| self.store.save_image(&album.id, CATALOGUE_COVER, &jpeg))
                .is_ok()
        }) {
            album.cover = Some(CATALOGUE_COVER.to_string());
        }
        self.store.save(&album)?;
        Ok(album)
    }

    /// Fills the lengths the release of `source` leaves out from the other catalogue's same pressing: the one it
    /// links to, else the first found under its catalogue number. Only when each side lists as many tracks there, so
    /// that they line up.
    fn borrow_lengths(&self, source: Source, release: &mut Release) {
        if release.tracks.iter().all(|t| t.seconds.is_some()) {
            return;
        }
        let sources = self.sources.lock().unwrap().clone();
        let Some(other) =
            (self.catalogs.iter()).find(|c| c.source() != source && sources.contains(&c.source()))
        else {
            return;
        };
        let linked = match other.source() {
            Source::Discogs => release.discogs_id.clone(),
            Source::MusicBrainz => release.musicbrainz_id.clone(),
        };
        let number = pressing::compact(&release.catalogue_number);
        let id = linked.or_else(|| {
            if number.is_empty() {
                return None;
            }
            let criteria = Criteria {
                catalogue_number: Some(release.catalogue_number.clone()),
                ..Criteria::default()
            };
            (other.search(&criteria).ok()?.into_iter())
                .find(|c| pressing::compact(&c.catalogue_number) == number)
                .map(|c| c.id)
        });
        // The lengths only help find the tracks: the release applies without them.
        let Some(borrowed) = id.and_then(|id| other.release(&id).ok()) else {
            return;
        };
        let sides = |r: &Release| {
            r.tracks
                .iter()
                .map(|t| side_letter(&t.position))
                .collect::<Vec<_>>()
        };
        if sides(release) != sides(&borrowed) {
            return;
        }
        for (track, from) in release.tracks.iter_mut().zip(borrowed.tracks) {
            track.seconds = track.seconds.or(from.seconds);
        }
    }

    /// Brings the album back as it was before the last release was applied to it.
    pub fn undo_release(&self, album: &str) -> Result<Album> {
        let before = (self.before_release.lock().unwrap())
            .take_if(|before| before.id == album)
            .context("no release to undo")?;
        self.store.save(&before)?;
        Ok(before)
    }

    /// Names each recorded side's tracks after a tracklist's, splitting it anew when their counts differ, by the
    /// tracks' lengths when it gives any; with a `previous` tracklist, only the sides untitled or titled after it.
    fn name_tracks(
        &self,
        album: &mut Album,
        tracklist: &[ReleaseTrack],
        previous: Option<&[ReleaseTrack]>,
    ) -> Result<()> {
        let unmarked = unmarked(album);
        let by_side = tracks_by_side(tracklist, &album.sides, &unmarked);
        let previous = previous.map(|p| tracks_by_side(p, &album.sides, &unmarked));
        for (s, (side, tracks)) in album.sides.iter_mut().zip(by_side).enumerate() {
            let titles = || side.tracks.iter().map(|t| t.title.as_str());
            let renamable = previous.as_ref().is_none_or(|p| {
                titles().all(str::is_empty) || titles().eq(p[s].iter().map(|t| t.title.as_str()))
            });
            if side.frames == 0 || tracks.is_empty() || !renamable {
                continue;
            }
            match side.tracks.len() == tracks.len() {
                true => name(&mut side.tracks, &tracks),
                false => {
                    let levels = self.store.levels(&album.id, &side.file)?;
                    let named: Vec<_> = tracks.into_iter().cloned().collect();
                    let window = levels::window(side.rate);
                    side.tracks = side_tracks(&levels, window, side.frames, &side.music, &named);
                }
            }
        }
        Ok(())
    }

    fn ensure_not_recording(&self, album: &str) -> Result<()> {
        let recording = self.recording.lock().unwrap();
        ensure!(
            recording.as_ref().is_none_or(|r| r.album != album),
            "this record is being recorded"
        );
        Ok(())
    }

    fn edit(
        &self,
        album: &str,
        side: usize,
        f: impl FnOnce(&dyn Store, &str, &mut Side) -> Result<()>,
    ) -> Result<Album> {
        let mut album = self.store.album(album)?;
        let s = album.sides.get_mut(side).context("no such side")?;
        f(self.store.as_ref(), &album.id, s)?;
        self.store.save(&album)?;
        Ok(album)
    }

    /// Submits to the fingerprint service, in the name of the user whose key was set, the sound of every track
    /// identified with a MusicBrainz recording: only once the user agreed to it.
    pub fn submit_fingerprints(&self, album: &str) -> Result<Vec<u64>> {
        let user = (self.acoustid_key.lock().unwrap().clone())
            .context("no AcoustID user key: add it in Settings")?;
        let fingerprints = self
            .fingerprints
            .as_ref()
            .context("no fingerprint service")?;
        let album = self.store.album(album)?;
        let submissions = (album.sides.iter())
            .flat_map(|side| side.tracks.iter().map(move |track| (side, track)))
            .filter_map(|(side, track)| Some((side, track, track.musicbrainz_recording.clone()?)))
            .map(|(side, track, recording)| {
                let (mono, seconds) = self.fingerprint_sound(&album.id, side, track)?;
                Ok(Submission {
                    mono,
                    seconds,
                    musicbrainz_recording: recording,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            !submissions.is_empty(),
            "no track has a MusicBrainz recording"
        );
        fingerprints.submit(&user, &submissions)
    }

    pub fn submission_status(&self, ids: &[u64]) -> Result<Vec<SubmissionStatus>> {
        (self.fingerprints.as_ref())
            .context("no fingerprint service")?
            .submission_status(ids)
    }

    pub fn set_format(&self, album: &str, format: Format) -> Result<Album> {
        let mut album = self.store.album(album)?;
        album.format = format;
        self.store.save(&album)?;
        Ok(album)
    }

    /// A page opening MusicBrainz's release editor filled with the album, for a release missing from it.
    pub fn musicbrainz_seed(&self, album: &str) -> Result<String> {
        Ok(contributions::musicbrainz_seed(&self.store.album(album)?))
    }

    /// The release MusicBrainz's editor made from the album's seed.
    pub fn set_musicbrainz_id(&self, album: &str, mbid: String) -> Result<Album> {
        let mut album = self.store.album(album)?;
        album.musicbrainz_id = Some(mbid);
        self.store.save(&album)?;
        Ok(album)
    }

    /// The user's collection as last fetched.
    pub fn collection(&self) -> Result<Vec<Candidate>> {
        self.store.collection()
    }

    /// Fetches the user's collection anew, and keeps it.
    pub fn refresh_collection(&self) -> Result<Vec<Candidate>> {
        let releases = self.owned()?.releases()?;
        self.store.save_collection(&releases)?;
        Ok(releases)
    }

    /// Forgets the collection of the user who signed out.
    pub fn forget_collection(&self) -> Result<()> {
        self.store.save_collection(&[])
    }

    /// Adds the album's Discogs release to the user's collection, first: the collection with it.
    pub fn add_to_collection(&self, album: &str) -> Result<Vec<Candidate>> {
        let album = self.store.album(album)?;
        let id = album.discogs_id.context("no Discogs release")?;
        self.owned()?.add(&id)?;
        let mut collection = self.store.collection()?;
        collection.insert(
            0,
            Candidate {
                source: Source::Discogs,
                id,
                artist: album.artist,
                title: album.title,
                year: album.year,
                label: album.label,
                catalogue_number: album.catalogue_number,
                country: album.country,
                format: String::new(),
                thumbnail: None,
                barcode: album.barcode,
                runouts: Vec::new(),
                score: 0,
                reason: String::new(),
            },
        );
        self.store.save_collection(&collection)?;
        Ok(collection)
    }

    /// A new album named after a Discogs release of the user's collection, to record; none when it fails.
    pub fn rip_from_collection(&self, release: &str) -> Result<Album> {
        let album = self.create_album()?;
        self.apply_release(&album.id, Source::Discogs, release)
            .or_else(|e| {
                self.store.delete(&album.id)?;
                Err(e)
            })
    }

    fn owned(&self) -> Result<&Arc<dyn Collection>> {
        self.collection.as_ref().context("no collection")
    }

    /// Up to the track's first `FINGERPRINT_SECONDS` in mono at `FINGERPRINT_RATE`, and its whole length in seconds.
    fn fingerprint_sound(
        &self,
        album: &str,
        side: &Side,
        track: &Track,
    ) -> Result<(Vec<i16>, u32)> {
        let length = track.end - track.start;
        let frames = length.min(FINGERPRINT_SECONDS * u64::from(side.rate));
        let mut mono = Vec::with_capacity(usize::try_from(frames)?);
        self.store
            .read(album, &side.file, track.start, frames, &mut |chunk| {
                mono.extend(chunk.iter().map(|[l, r]| (l + r) / 2.0));
            })?;
        Ok((
            resample(&mono, side.rate, FINGERPRINT_RATE),
            u32::try_from(length / u64::from(side.rate))?,
        ))
    }
}

/// The tracklist's tracks of each side: by the letter of their position (`AA` being the flip side), a side of
/// `unmarked` keeping as many as it holds once split while no later side lists its own, the rest dealt to the sides
/// after it; the tracks without a side dealt to the recorded sides listing none.
fn tracks_by_side<'a>(
    tracks: &'a [ReleaseTrack],
    sides: &[Side],
    unmarked: &[String],
) -> Vec<Vec<&'a ReleaseTrack>> {
    let mut by_side = vec![Vec::new(); sides.len()];
    let mut loose = Vec::new();
    for track in tracks {
        match side_letter(&track.position) {
            Some(letter) => {
                if let Some(side) = (0..sides.len()).find(|&s| side_name(s) == letter) {
                    by_side[side].push(track);
                }
            }
            None => loose.push(track),
        }
    }
    let open = |by_side: &[Vec<&ReleaseTrack>], from: usize| -> Vec<usize> {
        (from..sides.len())
            .filter(|&s| sides[s].frames > 0 && by_side[s].is_empty())
            .collect()
    };
    for s in 0..sides.len() {
        let letter = side_name(s);
        let held = sides[s].tracks.len();
        let later = (tracks.iter()).any(|t| side_letter(&t.position).is_some_and(|l| l > letter));
        if unmarked.contains(&letter) && held > 0 && held < by_side[s].len() && !later {
            let rest = by_side[s].split_off(held);
            let open = open(&by_side, s + 1);
            deal(rest, &open, sides, &mut by_side);
        }
    }
    let open = open(&by_side, 0);
    deal(loose, &open, sides, &mut by_side);
    by_side
}

/// Deals `tracks`, in order, to the `open` sides: by their lengths when all are printed, each side taking those best
/// matching its music's length, else as many as each holds once split. The last side takes the rest when dealt by
/// counts or still being recorded.
fn deal<'a>(
    tracks: Vec<&'a ReleaseTrack>,
    open: &[usize],
    sides: &[Side],
    by_side: &mut [Vec<&'a ReleaseTrack>],
) {
    let Some((&last, before)) = open.split_last() else {
        return;
    };
    let seconds: Option<Vec<u32>> = tracks.iter().map(|t| t.seconds).collect();
    let mut tracks = tracks.into_iter();
    let recording = sides[last].tracks.is_empty();
    match seconds.filter(|s| !s.is_empty()) {
        Some(seconds) => {
            let measured = if recording { before } else { open };
            let lengths: Vec<f64> = measured.iter().map(|&s| music_seconds(&sides[s])).collect();
            for (&s, count) in measured.iter().zip(partition(&seconds, &lengths)) {
                by_side[s].extend(tracks.by_ref().take(count));
            }
            if recording {
                by_side[last].extend(tracks);
            }
        }
        None => {
            for &s in before {
                by_side[s].extend(tracks.by_ref().take(sides[s].tracks.len()));
            }
            by_side[last].extend(tracks);
        }
    }
}

/// From the side's first track's start to its last's end, in seconds.
fn music_seconds(side: &Side) -> f64 {
    match (side.tracks.first(), side.tracks.last()) {
        (Some(first), Some(last)) => (last.end - first.start) as f64 / f64::from(side.rate),
        _ => 0.0,
    }
}

/// How many of the tracks, in order, each side takes for their `seconds` to best add up to its length: those left
/// over are for sides not recorded yet.
fn partition(seconds: &[u32], lengths: &[f64]) -> Vec<usize> {
    let sums: Vec<f64> = std::iter::once(0.0)
        .chain(seconds.iter().scan(0.0, |sum, &s| {
            *sum += f64::from(s);
            Some(*sum)
        }))
        .collect();
    let mut cost: Vec<f64> = (0..sums.len())
        .map(|j| if j == 0 { 0.0 } else { f64::INFINITY })
        .collect();
    let mut choices = Vec::new();
    for &length in lengths {
        let mut next = vec![f64::INFINITY; sums.len()];
        let mut from = vec![0; sums.len()];
        for j in 0..sums.len() {
            for i in 0..=j {
                let c = cost[i] + (length - (sums[j] - sums[i])).abs();
                if c < next[j] {
                    (next[j], from[j]) = (c, i);
                }
            }
        }
        cost = next;
        choices.push(from);
    }
    let mut j = (0..sums.len())
        .min_by(|&a, &b| cost[a].total_cmp(&cost[b]))
        .unwrap();
    let mut counts = vec![0; lengths.len()];
    for (k, from) in choices.iter().enumerate().rev() {
        counts[k] = j - from[j];
        j = from[j];
    }
    counts
}

/// The sides whose label lists its titles without markers, when the album's tracks are named after its photos.
fn unmarked(album: &Album) -> Vec<String> {
    match album.discogs_id.is_some() || album.musicbrainz_id.is_some() {
        true => Vec::new(),
        false => photo::unmarked_sides(&album.photos),
    }
}

/// The tracklist the album's tracks are named after: its release's once one was applied, else its photos'.
fn tracklist(album: &Album) -> &[ReleaseTrack] {
    match album.discogs_id.is_some() || album.musicbrainz_id.is_some() {
        true => &album.tracklist,
        false => &album.reading.tracks,
    }
}

/// The tracklist's tracks of side `side`, as `tracks_by_side` deals them once it has sound: being recorded maybe.
fn tracks_of_side(album: &Album, side: usize) -> Vec<ReleaseTrack> {
    let mut sides = album.sides.clone();
    sides[side].frames = 1;
    let mut by_side = tracks_by_side(tracklist(album), &sides, &unmarked(album));
    by_side.swap_remove(side).into_iter().cloned().collect()
}

/// The tracks of a side, recorded so far or whole, split after its tracklist's `named` and named after them by
/// position: by their lengths when it gives any, else at its silences into as many at most.
fn side_tracks(
    levels: &[Level],
    window: u64,
    frames: u64,
    music: &[f32],
    named: &[ReleaseTrack],
) -> Vec<Track> {
    let seconds: Vec<_> = named.iter().map(|t| t.seconds).collect();
    let mut tracks = match seconds.iter().any(Option::is_some) {
        true => split::timed_tracks(levels, window, frames, &seconds, music),
        false => {
            let tracks = split::tracks(levels, window, frames, None, music);
            match tracks.len() > named.len() && !named.is_empty() {
                true => split::tracks(levels, window, frames, Some(named.len()), music),
                false => tracks,
            }
        }
    };
    name(&mut tracks, &named.iter().collect::<Vec<_>>());
    tracks
}

/// Names tracks after a tracklist's, by position.
fn name(tracks: &mut [Track], named: &[&ReleaseTrack]) {
    for (track, named) in tracks.iter_mut().zip(named) {
        track.title = named.title.clone();
        track.artist = named.artist.clone();
        track.musicbrainz_recording = named.musicbrainz_recording.clone();
        track.release_seconds = named.seconds;
        track.remixer.clone_from(&named.remixer);
        track.producer.clone_from(&named.producer);
    }
}

/// The tempo, key and tuning of the tracks of `album`'s sides, those of the take `file` only when given, in parallel,
/// and those sides' speed from them.
fn analyse_sides(store: &dyn Store, album: &str, file: Option<&str>) -> Result<Album> {
    let analysed = store.album(album)?;
    let chosen = |side: &Side| file.is_none_or(|f| side.file == f);
    let analyses: HashMap<_, _> = threads::scope(|scope| {
        let analysers: Vec<_> = (analysed.sides.iter().filter(|s| chosen(s)))
            .flat_map(|side| side.tracks.iter().map(move |track| (side, track)))
            .map(|(side, track)| {
                let analysis =
                    scope.spawn(|| analysis_of(store, &analysed.id, &side.file, side.rate, track));
                ((side.file.as_str(), track.start, track.end), analysis)
            })
            .collect();
        (analysers.into_iter())
            .map(|(track, analysis)| Ok((track, analysis.join().unwrap()?)))
            .collect::<Result<_>>()
    })?;
    // Read again: the album may have been edited meanwhile, and only tracks left as they were are analysed.
    let mut album = store.album(album)?;
    for side in album.sides.iter_mut().filter(|s| chosen(s)) {
        for track in &mut side.tracks {
            if let Some(analysis) = analyses.get(&(side.file.as_str(), track.start, track.end)) {
                analysed_as(track, analysis, side.rate);
            }
        }
        side.speed = speed::check(side);
    }
    store.save(&album)?;
    Ok(album)
}

fn analysis_of(
    store: &dyn Store,
    album: &str,
    file: &str,
    rate: u32,
    track: &Track,
) -> Result<rip_analysis::Analysis> {
    let mut analyser = Analyser::new(rate);
    store.read(
        album,
        file,
        track.start,
        track.end - track.start,
        &mut |frames| analyser.push(frames),
    )?;
    Ok(analyser.finish())
}

fn analysed_as(track: &mut Track, analysis: &rip_analysis::Analysis, rate: u32) {
    track.bpm = analysis.grid.map(|g| g.bpm);
    track.grid = analysis.grid.map(|g| BeatGrid {
        bpm: g.bpm,
        downbeat: track.start + (g.downbeat_seconds * f64::from(rate)) as u64,
    });
    track.key = analysis.key.map(|k| k.name());
    track.tuning_cents = analysis.tuning_cents;
}

fn side_letter(position: &str) -> Option<String> {
    let letters = (position.chars())
        .take_while(char::is_ascii_alphabetic)
        .collect::<String>()
        .to_uppercase();
    match letters.as_str() {
        "" => None,
        "AA" => Some("B".to_string()),
        letters => Some(letters[..1].to_string()),
    }
}

/// `samples` at `to` Hz, through a Hann-windowed sinc low-pass below the slower rate's Nyquist frequency.
fn resample(samples: &[f32], from: u32, to: u32) -> Vec<i16> {
    use std::f64::consts::PI;
    let step = f64::from(from) / f64::from(to);
    // Twice the cutoff, in cycles per input sample: a tenth below Nyquist leaves the window room to fall.
    let band = 0.9 / step.max(1.0);
    let half = 8.0 / band;
    let len = samples.len() as u64 * u64::from(to) / u64::from(from);
    (0..len)
        .map(|n| {
            let center = n as f64 * step;
            let first = (center - half).ceil().max(0.0) as usize;
            let last = ((center + half) as usize).min(samples.len() - 1);
            let sum: f64 = (first..=last)
                .map(|k| {
                    let d = k as f64 - center;
                    let x = PI * band * d;
                    let sinc = if x == 0.0 { 1.0 } else { x.sin() / x };
                    let window = 0.5 + 0.5 * (PI * d / half).cos();
                    f64::from(samples[k]) * band * sinc * window
                })
                .sum();
            (sum.clamp(-1.0, 1.0) * f64::from(i16::MAX)).round() as i16
        })
        .collect()
}

/// Writes the take as the callback captures it, until stopped or failing, then saves its side; armed, it first waits
/// for the record to start.
struct Writer {
    stream: Option<Box<dyn Any + Send>>,
    frames: Consumer<[f32; 2]>,
    /// An imported file's frames, pushed to `frames` as they decode.
    import: Option<(Decoding, Producer<[f32; 2]>)>,
    state: State,
    store: Arc<dyn Store>,
    album: String,
    file: String,
    rate: u32,
    mono: Mono,
    /// Seconds of silence after music that end the recording, 0 for never: `None` ends it on neither silence nor
    /// a locked groove, as an imported file.
    stop_after_silence: Option<u32>,
    shared: Arc<Shared>,
    log: Log,
}

enum State {
    Armed(Armed),
    Recording(Recorded),
}

impl Writer {
    fn run(mut self) -> Result<Album> {
        let mut flushed = Instant::now();
        let window = levels::window(self.rate) as usize;
        let written = (|| -> Result<()> {
            loop {
                for note in std::mem::take(&mut *self.shared.notes.lock().unwrap()) {
                    self.log.decide(note);
                }
                if self.shared.stop.load(Ordering::Acquire) {
                    // Closed before the last read: what the callback pushed until then is all written.
                    self.stream = None;
                }
                if let Some((pcm, frames)) = &mut self.import
                    && self.stream.is_some()
                {
                    match pcm.next().transpose()? {
                        Some(decoded) => {
                            frames
                                .write_chunk_uninit(decoded.len())?
                                .fill_from_iter(decoded);
                        }
                        None => {
                            self.stream = None;
                            self.log.decide("stop: end of the file".to_string());
                            let _ = self.shared.stop_reason.set(StopReason::EndOfFile);
                        }
                    }
                }
                let available = self.frames.slots();
                if available == 0 && self.shared.glitches.unplugged.load(Ordering::Acquire) {
                    self.log.decide("stop: the input was unplugged".to_string());
                    let _ = self.shared.stop_reason.set(StopReason::Unplugged);
                    return Ok(());
                }
                if available > 0 {
                    let chunk = self.frames.read_chunk(available)?;
                    let (first, second) = chunk.as_slices();
                    // A level at a time: a recording stopping on silence ends right at it.
                    for part in first.chunks(window).chain(second.chunks(window)) {
                        self.mono.push(part, &self.shared.analysis);
                        let reason = match &mut self.state {
                            State::Recording(recorded) => {
                                recorded.write(part, &self.shared, self.stop_after_silence)?
                            }
                            State::Armed(armed) => {
                                let begun = self.shared.begin.load(Ordering::Acquire);
                                let started = armed.push(part, &self.shared);
                                let Some(why) = started
                                    .or_else(|| begun.then(|| "start: by the user".to_string()))
                                else {
                                    self.log.hear(part, Some(armed.floor_db));
                                    continue;
                                };
                                self.log.decide(why);
                                let head = if armed.auto {
                                    armed.second
                                } else {
                                    armed.now()
                                };
                                let mut preroll = std::mem::take(&mut armed.preroll);
                                if !armed.auto {
                                    preroll.clear();
                                }
                                let mut recorded = Recorded::begin(
                                    &self.store,
                                    &self.album,
                                    &self.file,
                                    self.rate,
                                    head,
                                    &self.shared,
                                )?;
                                self.shared.armed.store(false, Ordering::Release);
                                let (a, b) = preroll.as_slices();
                                let reason = (a.chunks(window).chain(b.chunks(window)))
                                    .find_map(|part| {
                                        (recorded.write(
                                            part,
                                            &self.shared,
                                            self.stop_after_silence,
                                        ))
                                        .transpose()
                                    })
                                    .transpose()?;
                                self.state = State::Recording(recorded);
                                reason
                            }
                        };
                        if let Some((_, why)) = &reason {
                            self.log.decide(why.clone());
                        }
                        self.log.hear(part, None);
                        if let Some((reason, _)) = reason {
                            let _ = self.shared.stop_reason.set(reason);
                            return Ok(());
                        }
                    }
                    chunk.commit_all();
                }
                if self.stream.is_none() {
                    return Ok(());
                }
                if flushed.elapsed() >= FLUSH_EVERY {
                    if let State::Recording(recorded) = &mut self.state {
                        recorded.take.flush()?;
                        (self.shared.flushed).store(recorded.taken, Ordering::Release);
                    }
                    flushed = Instant::now();
                }
                if available == 0 {
                    threads::sleep(Duration::from_millis(10));
                }
            }
        })();
        self.stream = None;
        match (&written, self.shared.stop_reason.get()) {
            (Err(e), _) => self.log.decide(format!("stop: failed: {e:#}")),
            (Ok(()), None) => self.log.decide("stop: by the user".to_string()),
            (Ok(()), Some(_)) => {}
        }
        let music = self.shared.music.lock().unwrap().clone();
        let log = match self.state {
            State::Recording(_) => self.file.clone(),
            // Beside the album's sides, for a record that never started to tell why.
            State::Armed(_) => format!(
                "armed-{}",
                SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis()
            ),
        };
        let logged = (self.store).save_log(&self.album, &log, &self.log.finish(&music));
        let State::Recording(recorded) = self.state else {
            // Stopped before the record started: no side was made of it.
            written.and(logged)?;
            return self.store.album(&self.album);
        };
        let Recorded {
            take,
            levels,
            taken,
            head,
            live,
            analyses,
            ..
        } = recorded;
        // Stopping waits for the analysis under way, not for those of tracks whose bounds moved since.
        self.shared.written.store(true, Ordering::Release);
        drop(live);
        let finished = take.finish();
        let analysed = (analyses.join())
            .map_err(|_| anyhow!("the live analysis panicked"))
            .and_then(|analysed| analysed);
        let edit = self.shared.edits.lock().unwrap();
        let mut album = self.store.album(&self.album)?;
        let index = (album.sides.iter())
            .position(|s| s.file == self.file)
            .context("the side was deleted")?;
        let named = tracks_of_side(&album, index);
        let side = &mut album.sides[index];
        side.frames = taken;
        let mut music = std::mem::take(&mut *self.shared.music.lock().unwrap());
        side.music = music.split_off(head.min(music.len()));
        side.tracks = side_tracks(
            &levels,
            levels::window(self.rate),
            taken,
            &side.music,
            &named,
        );
        if let Ok(analyses) = &analysed {
            for track in &mut side.tracks {
                if let Some(analysis) = analyses.get(&(track.start, track.end)) {
                    analysed_as(track, analysis, self.rate);
                }
            }
        }
        side.speed = speed::check(side);
        self.store.save(&album)?;
        drop(edit);
        written
            .and(finished)
            .and(logged)
            .context("the side is kept up to the failure")?;
        analysed.context("the side is saved, its tracks not analysed")?;
        match self.shared.stop_reason.get() {
            // Decoded faster than it plays, a file is over before the live analysis reaches most of its tracks.
            Some(StopReason::EndOfFile) => {
                analyse_sides(self.store.as_ref(), &self.album, Some(&self.file))
                    .context("the side is saved, its tracks not analysed")
            }
            _ => Ok(album),
        }
    }
}

/// `f` of each export and its index, on as many threads as the cores can run beside each one's second channel
/// thread, lest an iPhone's two performance cores be fought over by more.
fn in_parallel<T: Send>(
    exports: &[Export],
    f: impl Fn(usize, &Export) -> Result<T> + Sync,
) -> Result<Vec<T>> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let next = AtomicUsize::new(0);
    let results: Vec<_> = (0..exports.len()).map(|_| Mutex::new(None)).collect();
    threads::scope(|scope| {
        for _ in 0..(cores / 2).clamp(1, exports.len().max(1)) {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(e) = exports.get(i) else { break };
                    let result = f(i, e).with_context(|| format!("{}/{}", e.folder, e.name));
                    *results[i].lock().unwrap() = Some(result);
                }
            });
        }
    });
    results
        .into_iter()
        .map(|r| r.into_inner().unwrap().unwrap())
        .collect()
}

/// Turns `part` into levels, and hands each channel's peak to the meters.
fn measure(
    meter: &mut Meter,
    part: &[[f32; 2]],
    levels: &mut Vec<Level>,
    shared: &Shared,
) -> [f32; 2] {
    let from = levels.len();
    meter.push(part, levels);
    let peaks = meter.take_peaks();
    for (peak, loudest) in shared.peaks.iter().zip(peaks) {
        peak.fetch_max(loudest.to_bits(), Ordering::Relaxed);
    }
    let level_ended = levels.len() > from;
    (shared.heard.lock().unwrap()).push(peaks[0].max(peaks[1]), level_ended);
    peaks
}

/// The loudest sample of each of the input's last levels with sound, whatever its pitch: what clips.
#[derive(Default)]
struct Heard {
    level: f32,
    peaks: VecDeque<f32>,
}

impl Heard {
    fn push(&mut self, peak: f32, level_ended: bool) {
        self.level = self.level.max(peak);
        if !level_ended {
            return;
        }
        if db(self.level) >= SOUND_DB {
            self.peaks.push_back(self.level);
        }
        if self.peaks.len() > ADVICE_SECONDS * LEVELS_PER_SECOND as usize {
            self.peaks.pop_front();
        }
        self.level = 0.0;
    }

    /// While armed, the needle may not be down yet: its groove's noise never asks for more gain.
    fn advice(&self, armed: bool) -> Option<LevelAdvice> {
        let loudest = db(self.peaks.iter().copied().fold(0.0, f32::max));
        let full = self.peaks.len() == ADVICE_SECONDS * LEVELS_PER_SECOND as usize;
        match loudest {
            _ if self.peaks.is_empty() => None,
            db if db > HOT_DB => Some(LevelAdvice::Hot),
            db if db >= LOW_DB => Some(LevelAdvice::Good),
            _ if full && !armed => Some(LevelAdvice::Low),
            _ => None,
        }
    }
}

/// Waits for the record to start, keeping what the input heard last from a whole second of it.
struct Armed {
    rate: u32,
    meter: Meter,
    /// `PRE_ROLL_SECONDS` to a second more.
    preroll: VecDeque<[f32; 2]>,
    /// The input's second the pre-roll starts on.
    second: usize,
    /// The sum of squares and the frames of the level being heard, over the whole band: a beat-only intro's kick and
    /// the needle's rumble are below `HIGH_PASS_HZ`.
    squares: f64,
    frames: u64,
    /// The last `PRE_ROLL_SECONDS` of levels, in dBFS.
    heard: VecDeque<f32>,
    /// Levels heard since the input opened.
    levels: usize,
    /// The floor: the level nine in ten of `heard` exceed, the hum of an idle input until the needle drops.
    floor_db: f32,
    /// Levels `START_ABOVE_DB` above the floor in a row.
    loud: u32,
    /// Levels at or below `NO_SIGNAL_DB` in a row.
    silent: u32,
    /// Whether the record starts the take, rather than `begin`.
    auto: bool,
}

impl Armed {
    fn new(rate: u32, auto: bool) -> Self {
        Self {
            rate,
            meter: Meter::new(rate),
            preroll: VecDeque::new(),
            second: 0,
            squares: 0.0,
            frames: 0,
            heard: VecDeque::new(),
            levels: 0,
            floor_db: db(0.0),
            loud: 0,
            silent: 0,
            auto,
        }
    }

    /// The input's second being heard.
    fn now(&self) -> usize {
        self.second + self.preroll.len() / self.rate as usize
    }

    /// Hears `part`: why the record started, once it did.
    fn push(&mut self, part: &[[f32; 2]], shared: &Shared) -> Option<String> {
        let second = self.rate as usize;
        self.preroll.extend(part);
        while self.preroll.len() >= (PRE_ROLL_SECONDS + 1) * second {
            self.preroll.drain(..second);
            self.second += 1;
        }
        measure(&mut self.meter, part, &mut Vec::new(), shared);
        let mut playing = false;
        for [l, r] in part {
            self.squares += f64::from(l * l + r * r);
            self.frames += 1;
            if self.frames < window(self.rate) {
                continue;
            }
            let level = db((self.squares / (2 * self.frames) as f64).sqrt() as f32);
            (self.squares, self.frames) = (0.0, 0);
            self.heard.push_back(level);
            if self.heard.len() > PRE_ROLL_SECONDS * LEVELS_PER_SECOND as usize {
                self.heard.pop_front();
            }
            self.levels += 1;
            self.floor_db = quantile(self.heard.iter().copied(), 0.1);
            playing |= self.levels == PLAYING_LEVELS && self.floor_db >= SILENCE_DB;
            self.silent = if level <= NO_SIGNAL_DB {
                self.silent + 1
            } else {
                0
            };
            // The median of the last five levels: a pop's or a click's level is not the record's.
            let level = quantile(self.heard.iter().rev().take(5).copied(), 0.5);
            self.loud = match level >= self.floor_db + START_ABOVE_DB {
                true => self.loud + 1,
                false => 0,
            };
        }
        (shared.no_signal).store(self.silent >= NO_SIGNAL_LEVELS, Ordering::Relaxed);
        if !self.auto {
            return None;
        }
        if playing {
            return Some(format!(
                "start: playing as armed, {:.1} dBFS for 2 s",
                self.floor_db
            ));
        }
        if self.loud >= START_LEVELS {
            return Some(format!(
                "start: {START_ABOVE_DB} dB above the floor ({:.1} dBFS) for 1 s",
                self.floor_db
            ));
        }
        let heard_music = levels::music_heard(&shared.music.lock().unwrap());
        heard_music.then(|| {
            format!(
                "start: music by the classifier at {} for 2 s",
                levels::SURE_MUSIC
            )
        })
    }
}

/// What a recording heard and decided in a second since its input opened: kept beside its take, it tells why the
/// recording started or stopped when it did.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Second {
    /// Seconds since the input opened.
    pub time: u32,
    /// The input's RMS over the second.
    pub level_db: f32,
    /// While armed, the floor the level must rise `START_ABOVE_DB` above.
    pub floor_db: Option<f32>,
    /// The host's classifier's probability of music around the second, when it gave one.
    pub music: Option<f32>,
    pub armed: bool,
    /// What was decided in the second, and why.
    pub decision: Option<String>,
}

/// A recording's `Second`s, as its input comes.
struct Log {
    rate: u32,
    frames: u32,
    squares: f64,
    second: Second,
    seconds: Vec<Second>,
}

impl Log {
    fn new(rate: u32) -> Self {
        Self {
            rate,
            frames: 0,
            squares: 0.0,
            second: Second::default(),
            seconds: Vec::new(),
        }
    }

    /// Hears `part` of the input, with the surface noise while armed.
    fn hear(&mut self, part: &[[f32; 2]], floor_db: Option<f32>) {
        self.squares += part
            .iter()
            .map(|[l, r]| f64::from(l * l + r * r))
            .sum::<f64>();
        self.frames += part.len() as u32;
        self.second.floor_db = floor_db;
        self.second.armed = floor_db.is_some();
        if self.frames >= self.rate {
            self.next();
        }
    }

    fn next(&mut self) {
        let rms = (self.squares / (2 * self.frames.max(1)) as f64).sqrt();
        self.second.level_db = db(rms as f32);
        let time = self.second.time + 1;
        let second = std::mem::replace(
            &mut self.second,
            Second {
                time,
                ..Second::default()
            },
        );
        self.seconds.push(second);
        (self.frames, self.squares) = (0, 0.0);
    }

    fn decide(&mut self, decision: String) {
        self.second.decision = Some(match self.second.decision.take() {
            Some(before) => format!("{before}; {decision}"),
            None => decision,
        });
    }

    /// The seconds heard, the last maybe in part, with `music`, the classifier's probability in each.
    fn finish(&mut self, music: &[f32]) -> Vec<Second> {
        if self.frames > 0 || self.second.decision.is_some() {
            self.next();
        }
        let mut seconds = std::mem::take(&mut self.seconds);
        for second in &mut seconds {
            second.music = music.get(second.time as usize).copied();
        }
        seconds
    }
}

/// A take as it is written, what its levels tell of its end, and its tracks so far.
struct Recorded {
    take: Box<dyn TakeWriter>,
    meter: Meter,
    levels: Vec<Level>,
    silence: Silence,
    groove: LockedGroove,
    taken: u64,
    /// The input's second the take starts on: the classifier's probabilities count from the input's opening.
    head: usize,
    /// Levels as of the last snapshot sent to `live`.
    sent: usize,
    live: Sender<Snapshot>,
    analyses: JoinHandle<Result<Analyses>>,
}

/// The analyses of the tracks of a take, by their bounds.
type Analyses = HashMap<(u64, u64), rip_analysis::Analysis>;

/// A take's levels and the classifier's probabilities of music, `frames` into it.
struct Snapshot {
    levels: Vec<Level>,
    frames: u64,
    music: Vec<f32>,
}

impl Recorded {
    /// Makes the take of `album`'s new side `file`, kept in the album from the start: should the app be killed, the
    /// take is found again.
    fn begin(
        store: &Arc<dyn Store>,
        album: &str,
        file: &str,
        rate: u32,
        head: usize,
        shared: &Arc<Shared>,
    ) -> Result<Self> {
        let take = store.record(album, file, rate)?;
        let edit = shared.edits.lock().unwrap();
        let mut record = store.album(album)?;
        record.sides.push(Side {
            file: file.to_string(),
            rate,
            frames: 0,
            tracks: Vec::new(),
            speed: None,
            music: Vec::new(),
        });
        store.save(&record)?;
        drop(edit);
        let (live, snapshots) = mpsc::channel();
        let (store, album, file, shared) = (
            Arc::clone(store),
            album.to_string(),
            file.to_string(),
            Arc::clone(shared),
        );
        Ok(Self {
            take,
            meter: Meter::new(rate),
            levels: Vec::new(),
            silence: Silence::default(),
            groove: LockedGroove::default(),
            taken: 0,
            head,
            sent: 0,
            live,
            // In a browser it would run at once, waiting for snapshots: only files are taken there, and their end
            // analyses their tracks whole.
            analyses: if cfg!(target_family = "wasm") {
                drop(snapshots);
                threads::spawn(|| Ok(Analyses::new()))
            } else {
                threads::spawn(move || {
                    live_tracks(store.as_ref(), &album, &file, rate, &shared, snapshots)
                })
            },
        })
    }

    /// Writes `part`, a level's frames at most: why the recording ends right after it, when it does.
    fn write(
        &mut self,
        part: &[[f32; 2]],
        shared: &Shared,
        stop_after_silence: Option<u32>,
    ) -> Result<Option<(StopReason, String)>> {
        let from = self.levels.len();
        let peaks = measure(&mut self.meter, part, &mut self.levels, shared);
        self.take.write(part, &self.levels[from..])?;
        self.taken += part.len() as u64;
        if peaks.into_iter().any(|p| p >= QUIET_PEAK) {
            shared.loud.store(self.taken, Ordering::Relaxed);
        }
        // Released after `loud`: a status reading these frames reads it as of them.
        shared.frames.store(self.taken, Ordering::Release);
        let silent = self.levels[from..]
            .iter()
            .map(|&l| self.silence.push(l))
            .max();
        let music = shared.music.lock().unwrap();
        let music = &music[self.head.min(music.len())..];
        let groove =
            (from + 1..=self.levels.len()).find_map(|n| self.groove.push(&self.levels[..n], music));
        if self.levels.len() >= self.sent + RESPLIT_SECONDS * LEVELS_PER_SECOND as usize {
            self.sent = self.levels.len();
            // Its receiver ends only on a failure, which the take's end returns.
            let _ = self.live.send(Snapshot {
                levels: self.levels.clone(),
                frames: self.taken,
                music: music.to_vec(),
            });
        }
        Ok(match (stop_after_silence, groove) {
            (None, _) | (Some(0), None) => None,
            (Some(_), Some(start)) => Some((
                StopReason::LockedGroove,
                format!(
                    "stop: locked groove since {:.1} s into the take",
                    start as f32 / LEVELS_PER_SECOND as f32
                ),
            )),
            (Some(seconds), None) => ended(music, seconds, silent, self.levels.len())
                .map(|why| (StopReason::Silence, why)),
        })
    }
}

/// Finds and names the tracks of the take `file` of `album` as its snapshots come, the latest only, into
/// `shared.live`, and analyses each once it is over and flushed: those analyses once the snapshots end.
fn live_tracks(
    store: &dyn Store,
    album: &str,
    file: &str,
    rate: u32,
    shared: &Shared,
    snapshots: Receiver<Snapshot>,
) -> Result<Analyses> {
    let mut analyses = Analyses::new();
    while let Ok(snapshot) = snapshots.recv() {
        let snapshot = snapshots.try_iter().last().unwrap_or(snapshot);
        // Read anew each time: the record may be identified while it is recorded.
        let record = store.album(album)?;
        let side = (record.sides.iter())
            .position(|s| s.file == file)
            .context("the side was deleted")?;
        let window = levels::window(rate);
        let named = tracks_of_side(&record, side);
        let mut tracks = side_tracks(
            &snapshot.levels,
            window,
            snapshot.frames,
            &snapshot.music,
            &named,
        );
        *shared.live.lock().unwrap() = tracks.clone();
        let flushed = shared.flushed.load(Ordering::Acquire);
        let over = tracks.len().saturating_sub(1);
        for (n, track) in tracks.iter_mut().enumerate() {
            let bounds = (track.start, track.end);
            let ended = shared.written.load(Ordering::Acquire);
            if n < over && track.end <= flushed && !ended && !analyses.contains_key(&bounds) {
                analyses.insert(bounds, analysis_of(store, album, file, rate, track)?);
            }
            if let Some(analysis) = analyses.get(&bounds) {
                analysed_as(track, analysis, rate);
            }
        }
        *shared.live.lock().unwrap() = tracks;
    }
    Ok(analyses)
}

/// Why a recording's music ended `seconds` ago, as of its `levels`th level, if it did: by the classifier's
/// probabilities of `music` while they keep up, else by its levels, `silent` in a row.
fn ended(music: &[f32], seconds: u32, silent: Option<u32>, levels: usize) -> Option<String> {
    let elapsed = levels / LEVELS_PER_SECOND as usize;
    if music.is_empty() || music.len() + MUSIC_LAG_SECONDS < elapsed {
        return (silent.is_some_and(|s| s >= seconds * LEVELS_PER_SECOND))
            .then(|| format!("stop: below {} dBFS for {seconds} s", levels::SILENCE_DB));
    }
    // Between songs the classifier hears no music either: the groove's noise must last longer than any gap.
    (levels::music_ended(&music[..music.len().min(elapsed)], seconds as usize)
        && silent.is_some_and(|s| s >= seconds * LEVELS_PER_SECOND))
    .then(|| format!("stop: no music by the classifier nor the levels for {seconds} s"))
}

/// Ends a recording the ripper does not capture, a browser page's, as it ends its own without a classifier: on
/// `seconds` of silence after music, never for 0.
pub struct SilenceStop {
    seconds: u32,
    meter: Meter,
    levels: Vec<Level>,
    silence: Silence,
}

impl SilenceStop {
    pub fn new(rate: u32, seconds: u32) -> Self {
        Self {
            seconds,
            meter: Meter::new(rate),
            levels: Vec::new(),
            silence: Silence::default(),
        }
    }

    /// Whether the recording ends with `frames`.
    pub fn push(&mut self, frames: &[[f32; 2]]) -> bool {
        self.levels.clear();
        self.meter.push(frames, &mut self.levels);
        let silent = self.levels.iter().map(|&l| self.silence.push(l)).max();
        self.seconds > 0 && ended(&[], self.seconds, silent, 0).is_some()
    }
}
