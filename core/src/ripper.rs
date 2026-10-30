//! The use cases: albums, recording a side, editing its tracks, exporting them.

use std::any::Any;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, ensure};
use rtrb::{Consumer, RingBuffer};

use crate::album::{Album, Exported, Side, side_name};
use crate::levels::{self, Meter};
use crate::ports::{Capture, Glitches, Input, Store, TakeWriter};
use crate::split;

/// Frames buffered between the audio callback and the take's writer: four seconds at 96 kHz.
const BUFFER_FRAMES: usize = 4 * 96_000;
const FLUSH_EVERY: Duration = Duration::from_secs(1);
/// A to Z.
const SIDES: usize = 26;
/// The meters' floor, in dBFS.
const FLOOR_DB: f32 = -90.0;
/// How fast a held peak falls back.
const DECAY_DB_PER_SECOND: f32 = 30.0;

pub struct Ripper {
    capture: Arc<dyn Capture>,
    store: Arc<dyn Store>,
    recording: Mutex<Option<Recording>>,
}

/// What a recording screen shows, polled a few times a second.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub recording: bool,
    pub rate: u32,
    pub frames: u64,
    /// Each channel's peak in dBFS, held and falling back as meters do.
    pub left_db: f32,
    pub right_db: f32,
    pub dropped: u64,
    pub errors: u64,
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

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    frames: AtomicU64,
    /// f32 bits: for positive floats their order is the integers'.
    peaks: [AtomicU32; 2],
    glitches: Arc<Glitches>,
}

impl Ripper {
    /// Makes whole again the sides left by an app killed while recording them.
    pub fn new(capture: Arc<dyn Capture>, store: Arc<dyn Store>) -> Result<Self> {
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
                side.tracks = split::tracks(&levels, levels::window(side.rate), side.frames, None);
                recovered |= side.frames > 0;
            }
            if recovered {
                store.save(&album)?;
            }
        }
        Ok(Self {
            capture,
            store,
            recording: Mutex::new(None),
        })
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

    pub fn set_details(
        &self,
        id: &str,
        artist: String,
        title: String,
        year: String,
    ) -> Result<Album> {
        let mut album = self.store.album(id)?;
        (album.artist, album.title, album.year) = (artist, title, year);
        self.store.save(&album)?;
        Ok(album)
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

    /// Records a new side of `album` from `input`, the system's default when `None`.
    pub fn start(&self, album: &str, input: Option<&str>) -> Result<()> {
        let mut recording = self.recording.lock().unwrap();
        if let Some(ended) = recording.take_if(|r| r.writer.is_finished()) {
            // Ended by a failure no `stop` came for: its side is saved already.
            let _ = ended.writer.join();
        }
        ensure!(recording.is_none(), "already recording");
        let mut record = self.store.album(album)?;
        let file = (0..SIDES)
            .map(|i| format!("side-{}.wav", side_name(i).to_lowercase()))
            .find(|f| record.sides.iter().all(|s| s.file != *f))
            .with_context(|| format!("a record has at most {SIDES} sides"))?;

        let (producer, consumer) = RingBuffer::new(BUFFER_FRAMES);
        let shared = Arc::new(Shared::default());
        let opened = self
            .capture
            .open(input, producer, Arc::clone(&shared.glitches))?;
        let take = self.store.record(album, &file, opened.rate)?;
        // Kept in the album from the start: should the app be killed, the take is found again.
        record.sides.push(Side {
            file: file.clone(),
            rate: opened.rate,
            frames: 0,
            tracks: Vec::new(),
        });
        self.store.save(&record)?;
        let writer = Writer {
            stream: Some(opened.stream),
            frames: consumer,
            take,
            meter: Meter::new(opened.rate),
            store: Arc::clone(&self.store),
            album: album.to_string(),
            file,
            rate: opened.rate,
            shared: Arc::clone(&shared),
        };
        *recording = Some(Recording {
            album: album.to_string(),
            rate: opened.rate,
            shared,
            writer: std::thread::spawn(move || writer.run()),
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
        Status {
            // Its writer ends early only on an error, which `stop` returns.
            recording: !r.writer.is_finished(),
            rate: r.rate,
            frames: r.shared.frames.load(Ordering::Relaxed),
            left_db,
            right_db,
            dropped: r.shared.glitches.dropped.load(Ordering::Relaxed),
            errors: r.shared.glitches.errors.load(Ordering::Relaxed),
        }
    }

    /// Ends the recording: its side is split into tracks. Should the take's writer have failed, the side is kept
    /// as far as it was written, and the failure returned.
    pub fn stop(&self) -> Result<Album> {
        let r = (self.recording.lock().unwrap().take()).context("not recording")?;
        r.shared.stop.store(true, Ordering::Release);
        r.writer
            .join()
            .map_err(|_| anyhow!("the take's writer panicked"))?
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

    /// The side's loudest peaks in `buckets` slices, to draw it.
    pub fn overview(&self, album: &str, side: usize, buckets: usize) -> Result<Vec<f32>> {
        let album = self.store.album(album)?;
        let side = album.sides.get(side).context("no such side")?;
        Ok(levels::overview(
            &self.store.levels(&album.id, &side.file)?,
            buckets,
        ))
    }

    /// Splits the side anew at its silences, into `count` tracks when known: titles are lost.
    pub fn resplit(&self, album: &str, side: usize, count: Option<usize>) -> Result<Album> {
        self.edit(album, side, |store, id, side| {
            let levels = store.levels(id, &side.file)?;
            side.tracks = split::tracks(&levels, levels::window(side.rate), side.frames, count);
            Ok(())
        })
    }

    pub fn split_at(&self, album: &str, side: usize, frame: u64) -> Result<Album> {
        self.edit(album, side, |_, _, side| side.split_at(frame))
    }

    pub fn merge_with_next(&self, album: &str, side: usize, track: usize) -> Result<Album> {
        self.edit(album, side, |_, _, side| side.merge_with_next(track))
    }

    /// Encodes every track into the music folder, in parallel.
    pub fn export(&self, album: &str) -> Result<Vec<Exported>> {
        let album = self.store.album(album)?;
        let exports = album.exports();
        std::thread::scope(|scope| {
            let encoders: Vec<_> = (exports.iter())
                .map(|e| {
                    scope.spawn(|| {
                        (self.store.export(&album.id, e))
                            .with_context(|| format!("{}/{}", e.folder, e.name))
                    })
                })
                .collect();
            encoders.into_iter().try_for_each(|e| e.join().unwrap())
        })?;
        Ok(exports
            .into_iter()
            .map(|e| Exported {
                folder: e.folder,
                name: e.name,
            })
            .collect())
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
}

/// Writes the take as the callback captures it, until stopped or failing, then saves its side.
struct Writer {
    stream: Option<Box<dyn Any + Send>>,
    frames: Consumer<[f32; 2]>,
    take: Box<dyn TakeWriter>,
    meter: Meter,
    store: Arc<dyn Store>,
    album: String,
    file: String,
    rate: u32,
    shared: Arc<Shared>,
}

impl Writer {
    fn run(mut self) -> Result<Album> {
        let mut levels = Vec::new();
        let mut flushed = Instant::now();
        let written = (|| -> Result<()> {
            loop {
                if self.shared.stop.load(Ordering::Acquire) {
                    // Closed before the last read: what the callback pushed until then is all written.
                    self.stream = None;
                }
                let available = self.frames.slots();
                if available > 0 {
                    let chunk = self.frames.read_chunk(available)?;
                    let (first, second) = chunk.as_slices();
                    for part in [first, second] {
                        let from = levels.len();
                        self.meter.push(part, &mut levels);
                        self.take.write(part, &levels[from..])?;
                        (self.shared.frames).fetch_add(part.len() as u64, Ordering::Relaxed);
                    }
                    chunk.commit_all();
                    for (peak, loudest) in self.shared.peaks.iter().zip(self.meter.take_peaks()) {
                        peak.fetch_max(loudest.to_bits(), Ordering::Relaxed);
                    }
                }
                if self.stream.is_none() {
                    return Ok(());
                }
                if flushed.elapsed() >= FLUSH_EVERY {
                    self.take.flush()?;
                    flushed = Instant::now();
                }
                if available == 0 {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        })();
        self.stream = None;
        let finished = self.take.finish();
        let frames = self.shared.frames.load(Ordering::Relaxed);
        let mut album = self.store.album(&self.album)?;
        let side = (album.sides.iter_mut())
            .find(|s| s.file == self.file)
            .context("the side was deleted")?;
        side.frames = frames;
        side.tracks = split::tracks(&levels, levels::window(self.rate), frames, None);
        self.store.save(&album)?;
        written
            .and(finished)
            .context("the side is kept up to the failure")?;
        Ok(album)
    }
}
