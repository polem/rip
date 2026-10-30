//! The use cases: albums, recording a side, editing its tracks, exporting them.

use std::any::Any;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, ensure};
use rtrb::{Consumer, RingBuffer};

use crate::album::{Album, Side, side_name};
use crate::levels::{self, Level, Meter};
use crate::ports::{Capture, Glitches, Input, Store, TakeWriter};
use crate::split;

/// Frames buffered between the audio callback and the take's writer: four seconds at 96 kHz.
const BUFFER_FRAMES: usize = 4 * 96_000;
const FLUSH_EVERY: Duration = Duration::from_secs(1);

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
    /// The loudest sample on each channel since the last poll.
    pub peak_left: f32,
    pub peak_right: f32,
    pub dropped: u64,
    pub errors: u64,
}

struct Recording {
    album: String,
    file: String,
    rate: u32,
    stream: Option<Box<dyn Any + Send>>,
    shared: Arc<Shared>,
    writer: JoinHandle<Result<Vec<Level>>>,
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
    pub fn new(capture: Arc<dyn Capture>, store: Arc<dyn Store>) -> Self {
        Self {
            capture,
            store,
            recording: Mutex::new(None),
        }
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

    pub fn save_album(&self, album: &Album) -> Result<()> {
        self.store.save(album)
    }

    pub fn delete_album(&self, id: &str) -> Result<()> {
        self.store.delete(id)
    }

    /// Records a new side of `album` from `input`, the system's default when `None`.
    pub fn start(&self, album: &str, input: Option<&str>) -> Result<()> {
        let mut recording = self.recording.lock().unwrap();
        ensure!(recording.is_none(), "already recording");
        let sides = self.album(album)?.sides;
        let file = (0..)
            .map(|i| format!("side-{}.wav", side_name(i).to_lowercase()))
            .find(|f| sides.iter().all(|s| s.file != *f))
            .unwrap();

        let (producer, consumer) = RingBuffer::new(BUFFER_FRAMES);
        let shared = Arc::new(Shared::default());
        let opened = self
            .capture
            .open(input, producer, Arc::clone(&shared.glitches))?;
        let take = self.store.record(album, &file, opened.rate)?;
        let meter = Meter::new(opened.rate);
        let writer = {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || drain(consumer, take, meter, &shared))
        };
        *recording = Some(Recording {
            album: album.to_string(),
            file,
            rate: opened.rate,
            stream: Some(opened.stream),
            shared,
            writer,
        });
        Ok(())
    }

    pub fn status(&self) -> Status {
        let recording = self.recording.lock().unwrap();
        let Some(r) = recording.as_ref() else {
            return Status::default();
        };
        let peak = |c: usize| f32::from_bits(r.shared.peaks[c].swap(0, Ordering::Relaxed));
        Status {
            // Its writer ends early only on an error, which `stop` returns.
            recording: !r.writer.is_finished(),
            rate: r.rate,
            frames: r.shared.frames.load(Ordering::Relaxed),
            peak_left: peak(0),
            peak_right: peak(1),
            dropped: r.shared.glitches.dropped.load(Ordering::Relaxed),
            errors: r.shared.glitches.errors.load(Ordering::Relaxed),
        }
    }

    /// Ends the recording: its side is added to the album, split into tracks.
    pub fn stop(&self) -> Result<Album> {
        let mut r = self
            .recording
            .lock()
            .unwrap()
            .take()
            .context("not recording")?;
        r.stream.take();
        r.shared.stop.store(true, Ordering::Release);
        let levels = r
            .writer
            .join()
            .map_err(|_| anyhow!("the take's writer panicked"))??;
        let frames = r.shared.frames.load(Ordering::Relaxed);
        let mut album = self.album(&r.album)?;
        album.sides.push(Side {
            tracks: split::tracks(&levels, levels::window(r.rate), frames, None),
            file: r.file,
            rate: r.rate,
            frames,
        });
        self.store.save(&album)?;
        Ok(album)
    }

    pub fn delete_side(&self, album: &str, side: usize) -> Result<Album> {
        let mut album = self.album(album)?;
        ensure!(side < album.sides.len(), "no side {side}");
        let removed = album.sides.remove(side);
        self.store.save(&album)?;
        self.store.remove_take(&album.id, &removed.file)?;
        Ok(album)
    }

    /// The side's loudest peaks in `buckets` slices, to draw it.
    pub fn overview(&self, album: &str, side: usize, buckets: usize) -> Result<Vec<f32>> {
        let album = self.album(album)?;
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
        self.edit(album, side, |_, _, side| {
            side.split_at(frame);
            Ok(())
        })
    }

    pub fn merge_with_next(&self, album: &str, side: usize, track: usize) -> Result<Album> {
        self.edit(album, side, |_, _, side| {
            side.merge_with_next(track);
            Ok(())
        })
    }

    /// Encodes every track into the music folder: returns their paths in it.
    pub fn export(&self, album: &str) -> Result<Vec<String>> {
        let album = self.album(album)?;
        album
            .exports()
            .into_iter()
            .map(|e| {
                self.store
                    .export(&album.id, &e)
                    .with_context(|| e.path.clone())?;
                Ok(e.path)
            })
            .collect()
    }

    fn album(&self, id: &str) -> Result<Album> {
        self.store
            .albums()?
            .into_iter()
            .find(|a| a.id == id)
            .with_context(|| format!("no album {id}"))
    }

    fn edit(
        &self,
        album: &str,
        side: usize,
        f: impl FnOnce(&dyn Store, &str, &mut Side) -> Result<()>,
    ) -> Result<Album> {
        let mut album = self.album(album)?;
        let s = album.sides.get_mut(side).context("no such side")?;
        f(self.store.as_ref(), &album.id, s)?;
        self.store.save(&album)?;
        Ok(album)
    }
}

/// Writes the take as the callback captures it, until stopped: returns its levels.
fn drain(
    mut frames: Consumer<[f32; 2]>,
    mut take: Box<dyn TakeWriter>,
    mut meter: Meter,
    shared: &Shared,
) -> Result<Vec<Level>> {
    let mut levels = Vec::new();
    let mut flushed = Instant::now();
    loop {
        // Read before draining: whatever was pushed before the stop is written.
        let stopping = shared.stop.load(Ordering::Acquire);
        let available = frames.slots();
        if available > 0 {
            let chunk = frames.read_chunk(available)?;
            let (first, second) = chunk.as_slices();
            for part in [first, second] {
                let from = levels.len();
                meter.push(part, &mut levels);
                take.write(part, &levels[from..])?;
                for (c, peak) in shared.peaks.iter().enumerate() {
                    let loudest = part.iter().map(|f| f[c].abs()).fold(0.0, f32::max);
                    peak.fetch_max(loudest.to_bits(), Ordering::Relaxed);
                }
            }
            chunk.commit_all();
            shared.frames.fetch_add(available as u64, Ordering::Relaxed);
        }
        if stopping {
            break;
        }
        if flushed.elapsed() >= FLUSH_EVERY {
            take.flush()?;
            flushed = Instant::now();
        }
        if available == 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    take.finish()?;
    Ok(levels)
}
