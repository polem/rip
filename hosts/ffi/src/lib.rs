//! The ripper for the mobile apps, through UniFFI.

#[cfg(target_os = "android")]
mod android;

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::ensure;
use capture_cpal::Cpal;
use catalog_discogs::Discogs;
use catalog_musicbrainz::MusicBrainz;
use fingerprints_acoustid::AcoustId;
use hound::{SampleFormat, WavSpec, WavWriter};
use rip_core::ports::{Catalog, Encoder, Fingerprints, Input, Output, Pcm, SubmissionStatus, Tag};
use rip_core::speed::SpeedCheck;
use rip_core::{
    Album, Analysis, BeatGrid, Candidate, Colour, ExportProgress, ExportState, Exported, Field,
    Format, LastExport, LevelAdvice, Line, Photo, PhotoKind, Playhead, Reading, ReleaseTrack, Side,
    SnapMode, Sound, Source, Status, StopReason, Track,
};
use store_files::Files;

uniffi::setup_scaffolding!();

#[uniffi::remote(Record)]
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
    pub copyright: String,
    pub discs: u32,
    pub size: String,
    pub discogs_id: Option<String>,
    pub musicbrainz_id: Option<String>,
    pub cover: Option<String>,
    pub sides: Vec<Side>,
    pub sound: Sound,
    pub format: Format,
    pub typed: Vec<Field>,
    pub photos: Vec<Photo>,
    pub reading: Reading,
    pub runout: Vec<String>,
    pub tracklist: Vec<ReleaseTrack>,
    pub last_export: Option<LastExport>,
}

#[uniffi::remote(Record)]
pub struct LastExport {
    pub fingerprint: u64,
    pub at: u64,
}

#[uniffi::remote(Enum)]
pub enum ExportState {
    Never,
    Current { at: u64 },
    Outdated { at: u64 },
}

#[uniffi::remote(Record)]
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
    pub copyright: String,
    pub search_artist: String,
    pub search_title: String,
}

#[uniffi::remote(Record)]
pub struct ReleaseTrack {
    pub position: String,
    pub title: String,
    pub artist: String,
    pub seconds: Option<u32>,
    pub musicbrainz_recording: Option<String>,
    pub remixer: String,
    pub producer: String,
}

#[uniffi::remote(Enum)]
pub enum Field {
    Artist,
    Title,
    Year,
    Label,
    CatalogueNumber,
    Barcode,
}

#[uniffi::remote(Record)]
pub struct Photo {
    pub lines: Vec<Line>,
    pub barcodes: Vec<String>,
    pub kind: PhotoKind,
    pub file: Option<String>,
    pub crop: Option<String>,
}

#[uniffi::remote(Enum)]
pub enum PhotoKind {
    Front,
    Back,
    Label { side: Option<String> },
    Runout,
    Other,
}

#[uniffi::remote(Record)]
pub struct Line {
    pub text: String,
    pub height: f32,
}

#[uniffi::remote(Enum)]
pub enum Format {
    Flac,
    Alac,
}

#[uniffi::remote(Record)]
pub struct SubmissionStatus {
    pub id: u64,
    pub status: String,
    pub acoustid: Option<String>,
}

#[uniffi::remote(Record)]
pub struct Sound {
    pub declick: bool,
    pub decrackle: bool,
    pub decrackle_sensitivity: f32,
    pub rumble: bool,
    pub rumble_hz: f32,
    pub mono_bass: bool,
    pub mono_bass_hz: f32,
    pub normalise: bool,
    pub colour: Colour,
    pub intensity: f32,
    pub deess: bool,
    pub deess_intensity: f32,
}

#[uniffi::remote(Enum)]
pub enum Colour {
    Neutral,
    Warm,
    Bright,
    Club,
    Punch,
    Wide,
}

#[uniffi::remote(Record)]
pub struct Side {
    pub file: String,
    pub rate: u32,
    pub frames: u64,
    pub tracks: Vec<Track>,
    pub speed: Option<SpeedCheck>,
    pub music: Vec<f32>,
}

#[uniffi::remote(Record)]
pub struct SpeedCheck {
    pub ratio: f64,
    pub confidence: f32,
    pub wrong_rpm: bool,
    pub lengths: Option<f64>,
}

#[uniffi::remote(Record)]
pub struct Track {
    pub start: u64,
    pub end: u64,
    pub title: String,
    pub artist: String,
    pub musicbrainz_recording: Option<String>,
    pub release_seconds: Option<u32>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub tuning_cents: Option<f32>,
    pub sound: Option<Sound>,
    pub grid: Option<BeatGrid>,
    pub remixer: String,
    pub producer: String,
}

#[uniffi::remote(Record)]
pub struct ExportProgress {
    pub tracks: Vec<f32>,
    pub seconds_left: Option<f64>,
}

#[uniffi::remote(Record)]
pub struct BeatGrid {
    pub bpm: f64,
    pub downbeat: u64,
}

#[uniffi::remote(Enum)]
pub enum SnapMode {
    Silence,
    Beat,
    Off,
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
    pub armed: bool,
    pub no_signal: bool,
    pub rate: u32,
    pub frames: u64,
    pub left_db: f32,
    pub right_db: f32,
    pub dropped: u64,
    pub errors: u64,
    pub quiet: bool,
    pub level_advice: Option<LevelAdvice>,
    pub stop_reason: Option<StopReason>,
    pub tracks: Vec<Track>,
}

#[uniffi::remote(Enum)]
pub enum LevelAdvice {
    Hot,
    Good,
    Low,
}

#[uniffi::remote(Enum)]
pub enum StopReason {
    Silence,
    LockedGroove,
    Unplugged,
    EndOfFile,
}

#[uniffi::remote(Record)]
pub struct Analysis {
    pub rate: u32,
    pub start: u64,
    pub samples: Vec<f32>,
}

#[uniffi::remote(Record)]
pub struct Playhead {
    pub frame: u64,
    pub playing: bool,
    pub processed: bool,
}

/// A point of a photo, relative to its size from its top left corner.
#[derive(uniffi::Record)]
pub struct Corner {
    pub x: f32,
    pub y: f32,
}

/// A track of a side, both counted from 0.
#[derive(uniffi::Record)]
pub struct TrackIndex {
    pub side: u32,
    pub track: u32,
}

/// An audio file being imported as a side.
#[derive(uniffi::Record)]
pub struct Import {
    /// As the file tells it, when it does.
    pub frames: Option<u64>,
    /// MP3 or AAC: not lossless.
    pub lossy: bool,
}

#[uniffi::remote(Record)]
pub struct Exported {
    pub folder: String,
    pub name: String,
}

#[uniffi::remote(Enum)]
pub enum Source {
    Discogs,
    MusicBrainz,
}

#[uniffi::remote(Record)]
pub struct Candidate {
    pub source: Source,
    pub id: String,
    pub artist: String,
    pub title: String,
    pub year: String,
    pub label: String,
    pub catalogue_number: String,
    pub country: String,
    pub format: String,
    pub thumbnail: Option<String>,
    pub barcode: String,
    pub runouts: Vec<String>,
    pub score: u32,
    pub reason: String,
}

/// A Discogs request token, and the page where the user authorises it.
#[derive(uniffi::Record)]
pub struct DiscogsAuthorization {
    pub token: String,
    pub secret: String,
    pub url: String,
}

#[derive(uniffi::Record)]
pub struct DiscogsToken {
    pub token: String,
    pub secret: String,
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

impl From<uniffi::UnexpectedUniFFICallbackError> for RipError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed { reason: e.reason }
    }
}

impl From<anyhow::Error> for RipError {
    fn from(e: anyhow::Error) -> Self {
        Self::Failed {
            reason: format!("{e:#}"),
        }
    }
}

type Result<T> = std::result::Result<T, RipError>;

/// The system's own lossless encoders: AudioToolbox on iOS and macOS.
#[uniffi::export(with_foreign)]
pub trait NativeEncoder: Send + Sync {
    /// Writes the file of `format` holding the 24-bit stereo WAV at `wav` to `output`, untagged.
    fn encode(&self, format: Format, wav: String, output: String) -> Result<()>;
}

/// The core's `Encoder` over a `NativeEncoder`, handed each track whole in a temporary WAV and encoding it into a
/// temporary file: one stateless call per track, safe for tracks encoded in parallel, with no PCM crossing the FFI.
/// Only the file's header is tagged in memory, its audio copied from disk.
struct Native(Arc<dyn NativeEncoder>);

impl Encoder for Native {
    fn encode(
        &self,
        format: Format,
        rate: u32,
        frames: &mut dyn Pcm,
        _: u64,
        tag: Tag,
        out: &mut dyn Output,
    ) -> anyhow::Result<()> {
        let wav = tempfile::Builder::new().suffix(".wav").tempfile()?;
        let spec = WavSpec {
            channels: 2,
            sample_rate: rate,
            bits_per_sample: 24,
            sample_format: SampleFormat::Int,
        };
        let mut writer = WavWriter::create(wav.path(), spec)?;
        loop {
            let chunk = frames.next(4096)?;
            if chunk.is_empty() {
                break;
            }
            for sample in chunk.as_flattened() {
                writer.write_sample(*sample)?;
            }
        }
        writer.finalize()?;
        let encoded = tempfile::NamedTempFile::new()?;
        let path = |file: &tempfile::NamedTempFile| file.path().display().to_string();
        self.0.encode(format, path(&wav), path(&encoded))?;
        drop(wav);
        let mut file = encoded.reopen()?;
        let (header, audio) = match format {
            Format::Flac => flac_header(&mut file)?,
            Format::Alac => m4a_header(&mut file)?,
        };
        let length = audio.end - audio.start;
        let mut tagged = tag(header)?;
        if format == Format::Alac {
            let mdat = tagged.len() - 8;
            ensure!(&tagged[mdat + 4..] == b"mdat", "the tags moved the audio");
            tagged[mdat..mdat + 4].copy_from_slice(&u32::try_from(8 + length)?.to_be_bytes());
        }
        out.write_all(&tagged)?;
        file.seek(SeekFrom::Start(audio.start))?;
        let copied = io::copy(&mut Read::by_ref(&mut file).take(length), out)?;
        ensure!(copied == length, "the encoded file was cut short");
        Ok(())
    }
}

/// The metadata blocks of a FLAC file, and where its frames are.
fn flac_header(file: &mut File) -> anyhow::Result<(Vec<u8>, Range<u64>)> {
    let mut header = vec![0; 4];
    file.read_exact(&mut header)?;
    loop {
        let at = header.len();
        header.resize(at + 4, 0);
        file.read_exact(&mut header[at..])?;
        let length = u32::from_be_bytes([0, header[at + 1], header[at + 2], header[at + 3]]);
        file.take(u64::from(length)).read_to_end(&mut header)?;
        if header[at] & 0x80 != 0 {
            let start = header.len() as u64;
            return Ok((header, start..file.metadata()?.len()));
        }
    }
}

/// The `ftyp` and `moov` of an MP4 file followed by an empty `mdat`, `moov` pointing after it, and where the
/// audio is: AudioToolbox writes `moov` after `mdat` once it outgrows the room it keeps for it ahead, which tags
/// would then move.
fn m4a_header(file: &mut File) -> anyhow::Result<(Vec<u8>, Range<u64>)> {
    let (mut ftyp, mut moov, mut audio) = (Vec::new(), Vec::new(), None);
    let mut at = 0;
    while at < file.metadata()?.len() {
        let mut atom = vec![0; 8];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut atom)?;
        let size = u64::from(u32::from_be_bytes([atom[0], atom[1], atom[2], atom[3]]));
        ensure!(size >= 8, "an MP4 atom of {size} bytes");
        let kept = match &atom[4..] {
            b"mdat" => {
                audio = Some(at + 8..at + size);
                None
            }
            b"ftyp" => Some(&mut ftyp),
            b"moov" => Some(&mut moov),
            _ => None,
        };
        if let Some(kept) = kept {
            Read::by_ref(file).take(size - 8).read_to_end(&mut atom)?;
            *kept = atom;
        }
        at += size;
    }
    let audio = audio.ok_or_else(|| anyhow::anyhow!("no audio in the MP4 file"))?;
    let start = (ftyp.len() + moov.len() + 8) as i64;
    rebase(&mut moov, start - audio.start as i64)?;
    Ok((
        [ftyp, moov, vec![0, 0, 0, 8], b"mdat".to_vec()].concat(),
        audio,
    ))
}

/// Moves the chunk offsets of the MP4 `atoms` by `by`.
fn rebase(atoms: &mut [u8], by: i64) -> anyhow::Result<()> {
    let mut at = 0;
    while at < atoms.len() {
        let size = u32::from_be_bytes(atoms[at..at + 4].try_into()?) as usize;
        ensure!(
            size >= 8 && at + size <= atoms.len(),
            "an MP4 atom of {size} bytes"
        );
        let kind: [u8; 4] = atoms[at + 4..at + 8].try_into()?;
        let content = &mut atoms[at + 8..at + size];
        match &kind {
            b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" => rebase(content, by)?,
            b"stco" => {
                for offset in content[8..].as_chunks_mut::<4>().0 {
                    let moved = i64::from(u32::from_be_bytes(*offset)) + by;
                    *offset = u32::try_from(moved)?.to_be_bytes();
                }
            }
            b"co64" => anyhow::bail!("64-bit chunk offsets"),
            _ => {}
        }
        at += size;
    }
    Ok(())
}

#[derive(uniffi::Object)]
pub struct TrackWav(Mutex<rip_core::TrackWav>);

#[uniffi::export]
impl TrackWav {
    /// The whole file's, wherever reading started.
    pub fn length(&self) -> u64 {
        self.0.lock().unwrap().length()
    }

    /// The next bytes, none once the track is read.
    pub fn read(&self) -> Result<Vec<u8>> {
        Ok(self.0.lock().unwrap().read()?)
    }
}

#[derive(uniffi::Object)]
pub struct Ripper {
    ripper: rip_core::Ripper,
    discogs: Arc<Discogs>,
}

#[uniffi::export]
impl Ripper {
    /// Albums and their takes are kept in `library`; tracks are exported into `music`, by `encoder` when given,
    /// else by Rust's. Discogs signs in with the app's consumer key and AcoustID is searched only when they were
    /// given at build time.
    #[uniffi::constructor]
    pub fn new(
        library: String,
        music: String,
        encoder: Option<Arc<dyn NativeEncoder>>,
    ) -> Result<Arc<Self>> {
        let discogs = Arc::new(
            match (
                option_env!("DISCOGS_CONSUMER_KEY"),
                option_env!("DISCOGS_CONSUMER_SECRET"),
            ) {
                (Some(key), Some(secret)) => Discogs::with_consumer(key, secret),
                _ => Discogs::anonymous(),
            },
        );
        let catalogs: Vec<Arc<dyn Catalog>> = vec![discogs.clone(), Arc::new(MusicBrainz::new())];
        let fingerprints = option_env!("ACOUSTID_CLIENT")
            .map(|key| Arc::new(AcoustId::new(key.to_string())) as Arc<dyn Fingerprints>);
        let ripper = rip_core::Ripper::new(
            Arc::new(Cpal),
            Arc::new(match encoder {
                Some(encoder) => Files::with_encoder(library, music, Box::new(Native(encoder))),
                None => Files::new(library, music),
            }),
            catalogs,
            fingerprints,
        )?
        .with_playback(Arc::new(Cpal))
        .with_collection(discogs.clone());
        Ok(Arc::new(Self { ripper, discogs }))
    }

    pub fn inputs(&self) -> Result<Vec<Input>> {
        Ok(self.ripper.inputs()?)
    }

    pub fn albums(&self) -> Result<Vec<Album>> {
        Ok(self.ripper.albums()?)
    }

    pub fn create_album(&self) -> Result<Album> {
        Ok(self.ripper.create_album()?)
    }

    pub fn set_field(&self, id: String, field: Field, value: String) -> Result<Album> {
        Ok(self.ripper.set_field(&id, field, value)?)
    }

    pub fn set_sources(&self, sources: Vec<Source>) {
        self.ripper.set_sources(sources);
    }

    /// Whether names read off photos are cleaned: shouted capitals in title case, versions in brackets.
    pub fn set_clean_names(&self, on: bool) {
        self.ripper.set_clean_names(on);
    }

    pub fn apply_photos(&self, album: String, photos: Vec<Photo>) -> Result<Album> {
        Ok(self.ripper.apply_photos(&album, photos)?)
    }

    pub fn add_photo(&self, album: String, photo: Photo, jpeg: Vec<u8>) -> Result<Album> {
        Ok(self.ripper.add_photo(&album, photo, &jpeg)?)
    }

    pub fn set_photo_kind(&self, album: String, photo: u32, kind: PhotoKind) -> Result<Album> {
        Ok(self.ripper.set_photo_kind(&album, photo as usize, kind)?)
    }

    pub fn delete_photo(&self, album: String, photo: u32) -> Result<Album> {
        Ok(self.ripper.delete_photo(&album, photo as usize)?)
    }

    pub fn photo_cover(&self, album: String, photo: u32, jpeg: Vec<u8>) -> Result<Album> {
        Ok(self.ripper.photo_cover(&album, photo as usize, &jpeg)?)
    }

    pub fn photo_crop(&self, album: String, photo: u32, jpeg: Vec<u8>) -> Result<Album> {
        Ok(self.ripper.photo_crop(&album, photo as usize, &jpeg)?)
    }

    pub fn next_side_listed(&self, album: String) -> Result<bool> {
        Ok(self.ripper.next_side_listed(&album)?)
    }

    pub fn apply_reading(&self, album: String, reading: Reading) -> Result<Album> {
        Ok(self.ripper.apply_reading(&album, reading)?)
    }

    /// Blocks: call it off the main thread.
    pub fn search_album(&self, album: String) -> Result<Vec<Candidate>> {
        Ok(self.ripper.search_album(&album)?)
    }

    /// Blocks: call it off the main thread, a while after the user stopped typing.
    pub fn suggest(&self, field: Field, typed: String) -> Result<Vec<String>> {
        Ok(self.ripper.suggest(field, &typed)?)
    }

    pub fn set_track_title(
        &self,
        id: String,
        side: u32,
        track: u32,
        title: String,
    ) -> Result<Album> {
        Ok(self
            .ripper
            .set_track_title(&id, side as usize, track as usize, title)?)
    }

    pub fn delete_album(&self, id: String) -> Result<()> {
        Ok(self.ripper.delete_album(&id)?)
    }

    /// Records the input's stereo pair `pair`, one of `input_pairs`.
    pub fn start(&self, album: String, input: Option<String>, pair: u16) -> Result<()> {
        Ok(self
            .ripper
            .start(&album, input.as_deref(), usize::from(pair))?)
    }

    /// Opens the input as `start` does, listened to and metered, its take started by `begin`.
    pub fn listen(&self, album: String, input: Option<String>, pair: u16) -> Result<()> {
        Ok(self
            .ripper
            .listen(&album, input.as_deref(), usize::from(pair))?)
    }

    /// Imports the audio file at `path` as a new side, as `start` records one, polled by `status` until it ends as
    /// `StopReason::EndOfFile`: the file is read until then.
    pub fn import_side(&self, album: String, path: String) -> Result<Import> {
        let audio = store_files::open_audio(Path::new(&path))?;
        let import = Import {
            frames: audio.frames,
            lossy: audio.lossy,
        };
        self.ripper.import_side(&album, audio)?;
        Ok(import)
    }

    pub fn begin(&self) {
        self.ripper.begin();
    }

    /// The input went away: the recording ends on the frames it gave, as `StopReason::Unplugged`.
    pub fn unplugged(&self) {
        self.ripper.unplugged();
    }

    /// Keeps `note` in the recording's log at the second it has reached: a gap the system made, a route change.
    pub fn note(&self, note: String) {
        self.ripper.note(&note);
    }

    pub fn status(&self) -> Status {
        self.ripper.status()
    }

    pub fn stop(&self) -> Result<Album> {
        Ok(self.ripper.stop()?)
    }

    /// Closes the input of an armed or listened recording, none open being no failure.
    pub fn disarm(&self) -> Result<()> {
        Ok(self.ripper.disarm()?)
    }

    /// The recording's sound since last taken, mono near 16 kHz, for a sound classifier: none when not recording.
    pub fn analysis(&self) -> Analysis {
        self.ripper.analysis()
    }

    /// The classifier's probability of music around `seconds` into the recording: it then ends the recording on
    /// its silence and confirms its gaps.
    pub fn push_music(&self, seconds: f64, probability: f32) {
        self.ripper.push_music(seconds, probability);
    }

    /// Plays the recording's input on the output, for headphones: on iOS, under a `.playAndRecord` session.
    pub fn set_monitor(&self, on: bool) {
        self.ripper.set_monitor(on);
    }

    /// Whether the next recording waits for the record to start, the 10 s before it kept at the head of the take.
    pub fn set_auto_start(&self, on: bool) {
        self.ripper.set_auto_start(on);
    }

    /// The rate the next recording is asked at, 0 for the input's best up to 96 kHz; `Status` gives the one used.
    pub fn set_sample_rate(&self, hz: u32) {
        self.ripper.set_sample_rate(hz);
    }

    /// The seconds of silence after music that end the next recording, 0 for never.
    pub fn set_stop_after_silence(&self, seconds: u32) {
        self.ripper.set_stop_after_silence(seconds);
    }

    pub fn delete_side(&self, album: String, side: u32) -> Result<Album> {
        Ok(self.ripper.delete_side(&album, side as usize)?)
    }

    /// Frames `from..to` of the side, drawn in `buckets`: a level per 50 ms at most.
    pub fn overview(
        &self,
        album: String,
        side: u32,
        from: u64,
        to: u64,
        buckets: u32,
    ) -> Result<Vec<f32>> {
        Ok(self
            .ripper
            .overview(&album, side as usize, from, to, buckets as usize)?)
    }

    pub fn play(&self, album: String, side: u32, from: u64, processed: bool) -> Result<()> {
        Ok(self.ripper.play(&album, side as usize, from, processed)?)
    }

    pub fn pause(&self) -> Result<()> {
        Ok(self.ripper.pause()?)
    }

    pub fn stop_playback(&self) -> Result<()> {
        Ok(self.ripper.stop_playback()?)
    }

    pub fn position(&self) -> Option<Playhead> {
        self.ripper.position()
    }

    /// Track `track` of side `side` as a WAV file from byte `offset`, as the music player streams it.
    pub fn track_wav(
        &self,
        album: String,
        side: u32,
        track: u32,
        offset: u64,
    ) -> Result<Arc<TrackWav>> {
        let wav = (self.ripper).track_wav(&album, side as usize, track as usize, offset)?;
        Ok(Arc::new(TrackWav(Mutex::new(wav))))
    }

    /// Waits for the album's normalising gain, measured once: measured ahead, its tracks play normalised from
    /// their first frame.
    pub fn measure_gain(&self, album: String) -> Result<()> {
        Ok(self.ripper.measure_gain(&album)?)
    }

    /// The album's sound, or a track's own: `None` brings back the default, or the album's for a track.
    pub fn set_sound(
        &self,
        album: String,
        track: Option<TrackIndex>,
        sound: Option<Sound>,
    ) -> Result<Album> {
        let track = track.map(|t| (t.side as usize, t.track as usize));
        Ok(self.ripper.set_sound(&album, track, sound)?)
    }

    /// Splits the side anew as applying its release did, named after its tracklist; at its silences without one.
    pub fn auto_split(&self, album: String, side: u32) -> Result<Album> {
        Ok(self.ripper.auto_split(&album, side as usize)?)
    }

    pub fn resplit(&self, album: String, side: u32, count: Option<u32>) -> Result<Album> {
        Ok(self
            .ripper
            .resplit(&album, side as usize, count.map(|c| c as usize))?)
    }

    /// Leaves the silence at each track's edges out of it, its cuts and titles kept.
    pub fn tighten(&self, album: String, side: u32) -> Result<Album> {
        Ok(self.ripper.tighten(&album, side as usize)?)
    }

    pub fn split_at(&self, album: String, side: u32, frame: u64) -> Result<Album> {
        Ok(self.ripper.split_at(&album, side as usize, frame)?)
    }

    pub fn merge_with_next(&self, album: String, side: u32, track: u32) -> Result<Album> {
        Ok(self
            .ripper
            .merge_with_next(&album, side as usize, track as usize)?)
    }

    /// Moves the cut between track `cut` and the next to `frame`, each kept at least a second long.
    pub fn move_cut(&self, album: String, side: u32, cut: u32, frame: u64) -> Result<Album> {
        Ok(self
            .ripper
            .move_cut(&album, side as usize, cut as usize, frame)?)
    }

    /// Where a handle dropped at `frame` lands.
    pub fn snap(&self, album: String, side: u32, frame: u64, mode: SnapMode) -> Result<u64> {
        Ok(self.ripper.snap(&album, side as usize, frame, mode)?)
    }

    /// Moves a track's start or end, never past its neighbours.
    pub fn trim(
        &self,
        album: String,
        side: u32,
        track: u32,
        start: Option<u64>,
        end: Option<u64>,
    ) -> Result<Album> {
        Ok(self
            .ripper
            .trim(&album, side as usize, track as usize, start, end)?)
    }

    pub fn remove_track(&self, album: String, side: u32, track: u32) -> Result<Album> {
        Ok(self
            .ripper
            .remove_track(&album, side as usize, track as usize)?)
    }

    /// Blocks until every track is encoded: call it off the main thread.
    pub fn export(&self, album: String) -> Result<Vec<Exported>> {
        Ok(self.ripper.export(&album)?)
    }

    /// The album's running export's progress, polled from another thread while `export` blocks.
    pub fn export_progress(&self, album: String) -> Option<ExportProgress> {
        self.ripper.export_progress(&album)
    }

    pub fn identify_by_sound(
        &self,
        album: String,
        side: u32,
        track: u32,
    ) -> Result<Vec<Candidate>> {
        Ok(self
            .ripper
            .identify_by_sound(&album, side as usize, track as usize)?)
    }

    pub fn apply_release(&self, album: String, source: Source, id: String) -> Result<Album> {
        Ok(self.ripper.apply_release(&album, source, &id)?)
    }

    pub fn undo_release(&self, album: String) -> Result<Album> {
        Ok(self.ripper.undo_release(&album)?)
    }

    /// Measures every track's tempo, key and tuning, and checks each side's speed: call it off the main thread.
    pub fn analyse(&self, album: String) -> Result<Album> {
        Ok(self.ripper.analyse(&album)?)
    }

    pub fn discogs_request_token(&self, callback: String) -> Result<DiscogsAuthorization> {
        let (token, secret, url) = self.discogs.request_token(&callback)?;
        Ok(DiscogsAuthorization { token, secret, url })
    }

    pub fn discogs_access_token(
        &self,
        token: String,
        secret: String,
        verifier: String,
    ) -> Result<DiscogsToken> {
        let (token, secret) = self.discogs.access_token(&token, &secret, &verifier)?;
        Ok(DiscogsToken { token, secret })
    }

    pub fn set_discogs_token(&self, token: Option<String>, secret: Option<String>) {
        self.discogs.set_token(token.zip(secret));
    }

    /// The user's Discogs collection as last fetched.
    pub fn collection(&self) -> Result<Vec<Candidate>> {
        Ok(self.ripper.collection()?)
    }

    /// Fetches the user's Discogs collection anew, a page of 100 releases at a time: call it off the main thread.
    pub fn refresh_collection(&self) -> Result<Vec<Candidate>> {
        Ok(self.ripper.refresh_collection()?)
    }

    pub fn forget_collection(&self) -> Result<()> {
        Ok(self.ripper.forget_collection()?)
    }

    /// Adds the album's Discogs release to the user's collection: the collection with it.
    pub fn add_to_collection(&self, album: String) -> Result<Vec<Candidate>> {
        Ok(self.ripper.add_to_collection(&album)?)
    }

    /// A new album named after a release of the user's Discogs collection.
    pub fn rip_from_collection(&self, release: String) -> Result<Album> {
        Ok(self.ripper.rip_from_collection(&release)?)
    }

    pub fn set_acoustid_key(&self, key: Option<String>) {
        // The build's own user key, from .env, until the user saves theirs.
        (self.ripper).set_acoustid_key(key.or(option_env!("ACOUSTID_USER").map(String::from)));
    }

    pub fn set_format(&self, album: String, format: Format) -> Result<Album> {
        Ok(self.ripper.set_format(&album, format)?)
    }

    /// Only once the user agreed to it; blocks: call it off the main thread.
    pub fn submit_fingerprints(&self, album: String) -> Result<Vec<u64>> {
        Ok(self.ripper.submit_fingerprints(&album)?)
    }

    pub fn submission_status(&self, ids: Vec<u64>) -> Result<Vec<SubmissionStatus>> {
        Ok(self.ripper.submission_status(&ids)?)
    }

    /// A page posting the album to MusicBrainz's release editor, to open in the browser.
    pub fn musicbrainz_seed(&self, album: String) -> Result<String> {
        Ok(self.ripper.musicbrainz_seed(&album)?)
    }

    /// The release MusicBrainz's editor made from the album's seed, as its `rip://musicbrainz?release_mbid=`
    /// redirect gives it.
    pub fn set_musicbrainz_id(&self, album: String, mbid: String) -> Result<Album> {
        Ok(self.ripper.set_musicbrainz_id(&album, mbid)?)
    }
}

/// A loopback URL serving `page` to the first request made to it: the browsers apps open take only http(s) URLs.
#[uniffi::export]
pub fn serve_page(page: String) -> Result<String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(anyhow::Error::from)?;
    let url = format!(
        "http://{}/",
        listener.local_addr().map_err(anyhow::Error::from)?
    );
    std::thread::spawn(move || {
        // Browsers open connections ahead, some never used: the page goes to the first that asks for it.
        for stream in listener.incoming().flatten() {
            if answer(stream, &page).is_ok() {
                break;
            }
        }
    });
    Ok(url)
}

fn answer(mut stream: TcpStream, page: &str) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    // Read whole before answering: closing on an unread request resets the connection, losing the answer.
    let mut request = Vec::new();
    let mut buffer = [0; 4096];
    while !request.ends_with(b"\r\n\r\n") {
        match stream.read(&mut buffer)? {
            0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            read => request.extend_from_slice(&buffer[..read]),
        }
    }
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
        page.len()
    )
}

/// What the photos show that could fill `field`, likeliest first.
#[uniffi::export]
pub fn photo_suggestions(photos: Vec<Photo>, field: Field) -> Vec<String> {
    rip_core::photo::suggestions(&photos, field)
}

/// What the photo likely shows, from its text and the shapes found in it.
#[uniffi::export]
pub fn guess_photo_kind(photo: Photo, square: bool, round: bool) -> PhotoKind {
    rip_core::photo::guess_kind(&photo, square, round)
}

/// The corners of the square around the record's label in the `width` × `height` RGBA photo, top left first and
/// clockwise, to straighten it round; none when no label is surely found.
#[uniffi::export]
pub fn label_corners(rgba: Vec<u8>, width: u32, height: u32) -> Option<Vec<Corner>> {
    rip_core::outline::label_corners(&rgba, width as usize, height as usize).map(corners)
}

/// The corners of the sleeve filling most of the `width` × `height` RGBA photo, as `label_corners`'.
#[uniffi::export]
pub fn sleeve_corners(rgba: Vec<u8>, width: u32, height: u32) -> Option<Vec<Corner>> {
    rip_core::outline::sleeve_corners(&rgba, width as usize, height as usize).map(corners)
}

fn corners(found: [[f32; 2]; 4]) -> Vec<Corner> {
    found.into_iter().map(|[x, y]| Corner { x, y }).collect()
}

/// Whether the side's speed is off enough to tell the user.
#[uniffi::export]
pub fn speed_warns(check: SpeedCheck) -> bool {
    check.warns()
}

/// The names of the stereo pairs of an input of `channels` named `name`: those the user gave, by pair, else after the
/// names the system gives its channels, when it does.
#[uniffi::export]
pub fn input_pairs(
    name: String,
    channels: u16,
    channel_names: Vec<String>,
    renamed: HashMap<u16, String>,
) -> Vec<String> {
    rip_core::inputs::pairs(&name, channels, &channel_names, &renamed)
}

/// The letter of the input pair `pair` of an interface with a phono switch, which the user may have to set.
#[uniffi::export]
pub fn phono_input(name: String, pair: u16) -> Option<String> {
    rip_core::inputs::phono_input(&name, pair).map(String::from)
}

/// The pair a recording takes from the input named `name` when none was chosen on it.
#[uniffi::export]
pub fn default_pair(name: String) -> u16 {
    rip_core::inputs::default_pair(&name)
}

/// A, B, C… for side `index`.
/// The releases of the user's collection whose id is not among `ripped`, the albums' Discogs releases.
#[uniffi::export]
pub fn not_ripped(collection: Vec<Candidate>, ripped: Vec<String>) -> Vec<Candidate> {
    rip_core::not_ripped(&collection, &ripped)
}

#[uniffi::export]
pub fn export_state(album: Album) -> ExportState {
    album.export_state()
}

#[uniffi::export]
pub fn side_name(index: u32) -> String {
    rip_core::album::side_name(index as usize)
}
