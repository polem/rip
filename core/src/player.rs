//! Playing a side's take, raw or through the chain its tracks are exported with.

use std::any::Any;
use std::collections::HashMap;
use std::io;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use rtrb::Producer;

use crate::album::{Album, Track};
use crate::loudness;
use crate::ports::Store;
use crate::sound::{Processor, Sound, normalising_gain};
use crate::threads::{self, JoinHandle};

/// Read from the take a tenth of a second at a time.
const BLOCKS_PER_SECOND: u64 = 10;

/// Where playback is, polled a few times a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playhead {
    /// In the side's take.
    pub frame: u64,
    pub playing: bool,
    pub processed: bool,
}

/// An album's normalising gain once measured over the sides that have a take, or why reading one failed.
pub(crate) type Gain = OnceLock<Result<f32, String>>;

/// Each album's gain by its tracks and their sounds, measuring or measured: the player opens a track again every
/// few seconds, which must not measure again.
pub(crate) type Gains = Mutex<HashMap<String, Arc<Gain>>>;

pub(crate) struct Playing {
    from: u64,
    end: u64,
    rate: u32,
    output_rate: u32,
    processed: bool,
    /// Frames the output pulled, at its rate.
    played: Arc<AtomicU64>,
    /// Frames the reader pushed, at the output's rate.
    pushed: Arc<AtomicU64>,
    /// The reader read to the side's end.
    read: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    reader: Option<JoinHandle<Result<()>>>,
    stream: Option<Box<dyn Any + Send>>,
}

impl Playing {
    pub(crate) fn playhead(&self) -> Playhead {
        let played = self.played.load(Ordering::Relaxed);
        let frame = self.from + played * u64::from(self.rate) / u64::from(self.output_rate);
        let ended = self.reader.as_ref().is_none_or(JoinHandle::is_finished)
            && played >= self.pushed.load(Ordering::Acquire);
        Playhead {
            // Converting the rate may leave out the last frame.
            frame: match ended && self.read.load(Ordering::Relaxed) {
                true => self.end,
                false => frame.min(self.end),
            },
            playing: self.stream.is_some() && !ended,
            processed: self.processed,
        }
    }

    /// Closes the output and ends the reader, returning its failure: the playhead stays where it was.
    pub(crate) fn pause(&mut self) -> Result<()> {
        self.stop.store(true, Ordering::Relaxed);
        self.stream = None;
        match self.reader.take() {
            Some(reader) => (reader.join()).map_err(|_| anyhow!("the take's reader panicked"))?,
            None => Ok(()),
        }
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What a reader needs to feed the output from frame `from` of side `side`.
pub(crate) struct Feed {
    pub store: Arc<dyn Store>,
    pub album: Album,
    pub side: usize,
    pub from: u64,
    pub processed: bool,
    /// Processed, only what declick removes.
    pub clicks: bool,
    pub gains: Arc<Gains>,
}

impl Feed {
    /// Starts reading into `frames` for an output opened at `output_rate`, pulling them into `played`.
    pub(crate) fn start(
        self,
        frames: Producer<[f32; 2]>,
        played: Arc<AtomicU64>,
        stream: Box<dyn Any + Send>,
        output_rate: u32,
    ) -> Playing {
        let side = &self.album.sides[self.side];
        let (stop, pushed, read) = (Arc::default(), Arc::default(), Arc::default());
        let mut playing = Playing {
            from: self.from,
            end: side.frames,
            rate: side.rate,
            output_rate,
            processed: self.processed,
            played,
            pushed: Arc::clone(&pushed),
            read: Arc::clone(&read),
            stop: Arc::clone(&stop),
            reader: None,
            stream: Some(stream),
        };
        let mut reader = Reader {
            frames,
            stop,
            pushed,
            read,
            resampler: Linear::new(side.rate, output_rate),
        };
        playing.reader = Some(threads::spawn(move || reader.run(&self)));
        playing
    }

    /// Hands `range` of the take to `f` a block at a time, until it is read or playback stops.
    fn read(
        &self,
        range: Range<u64>,
        stop: &AtomicBool,
        f: &mut dyn FnMut(&[[f32; 2]]) -> Result<()>,
    ) -> Result<()> {
        let side = &self.album.sides[self.side];
        let block = u64::from(side.rate) / BLOCKS_PER_SECOND;
        let mut frames = Vec::new();
        for start in range.clone().step_by(usize::try_from(block)?) {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            frames.clear();
            let length = block.min(range.end - start);
            (self.store).read(&self.album.id, &side.file, start, length, &mut |chunk| {
                frames.extend_from_slice(chunk)
            })?;
            f(&frames)?;
        }
        Ok(())
    }

    /// The side from `from` on in stretches each played through one chain: a track's, or between tracks the
    /// album's without normalising; when raw, one stretch through none.
    fn stretches(&self) -> Vec<(Range<u64>, Option<&Track>)> {
        let side = &self.album.sides[self.side];
        if !self.processed {
            return vec![(self.from..side.frames, None)];
        }
        let mut stretches = Vec::new();
        let mut at = self.from;
        for track in side.tracks.iter().filter(|t| t.end > self.from) {
            if track.start > at {
                stretches.push((at..track.start, None));
            }
            stretches.push((at.max(track.start)..track.end, Some(track)));
            at = track.end;
        }
        if at < side.frames {
            stretches.push((at..side.frames, None));
        }
        stretches
    }
}

/// The album's normalising gain, measured as export does on a thread of its own the first time: on a phone it takes
/// long enough that playback starts without it.
pub(crate) fn album_gain(store: &Arc<dyn Store>, album: &Album, gains: &Gains) -> Arc<Gain> {
    let sound = |track: &Track| track.sound.unwrap_or(album.sound);
    let tracks: Vec<_> = (album.sides.iter())
        .flat_map(|side| side.tracks.iter().map(move |track| (side, track)))
        .filter(|(_, track)| sound(track).normalise)
        .map(|(side, track)| {
            (
                side.file.clone(),
                side.rate,
                track.start..track.end,
                sound(track),
            )
        })
        .collect();
    let key = format!("{}{tracks:?}", album.id);
    let mut measured = gains.lock().unwrap();
    if let Some(gain) = measured.get(&key) {
        return Arc::clone(gain);
    }
    let gain = Arc::new(Gain::new());
    measured.insert(key, Arc::clone(&gain));
    let (store, id, set) = (Arc::clone(store), album.id.clone(), Arc::clone(&gain));
    threads::spawn(move || {
        let peaks = threads::scope(|scope| {
            let measures: Vec<_> = (tracks.iter())
                .map(|(file, rate, range, sound)| {
                    let (store, id) = (store.as_ref(), &id);
                    let stop = AtomicBool::new(false);
                    scope.spawn(move || {
                        loudness::measured(store, id, file, *rate, range.clone(), sound, &stop)
                    })
                })
                .collect();
            (measures.into_iter())
                .map(|m| {
                    match m
                        .join()
                        .map_err(|_| anyhow!("measuring a track panicked"))?
                    {
                        Ok(measured) => Ok(Some(measured.peak)),
                        Err(e) if missing_take(&e) => Ok(None),
                        Err(e) => Err(e),
                    }
                })
                .collect::<Result<Vec<_>>>()
        });
        let gain = peaks.map(|p| normalising_gain(p.into_iter().flatten().fold(0.0, f32::max)));
        set.set(gain.map_err(|e| format!("{e:#}"))).unwrap();
    });
    gain
}

/// A side without its take: a record imported without it, or a side not recorded yet.
fn missing_take(e: &anyhow::Error) -> bool {
    (e.chain()).any(|e| {
        e.downcast_ref::<io::Error>()
            .is_some_and(|e| e.kind() == io::ErrorKind::NotFound)
    })
}

/// What a seek starts the chain early by, for its filters to settle by the frame asked: the music player asks for
/// a track in several byte ranges, which must not click where they meet.
const PREROLL_SECONDS: u64 = 1;

/// A track of a side's take through its sound, as a 16-bit WAV file read on from any byte: the music player
/// streams it as it would a file.
pub struct TrackWav {
    store: Arc<dyn Store>,
    album: String,
    file: String,
    rate: u32,
    sound: Sound,
    /// The take's next frame to read, and the track's end.
    next: u64,
    end: u64,
    processor: Processor,
    gain: Option<Arc<Gain>>,
    /// The header's bytes still to hand, before the first frame's.
    header: Vec<u8>,
    /// Bytes of processed frames to leave out: those before the byte asked.
    skip: usize,
    length: u64,
}

const FRAME_BYTES: u64 = 4;

impl TrackWav {
    /// The WAV header's bytes: reading from there starts at the track's first frame.
    pub const HEADER: u64 = 44;

    pub(crate) fn new(
        store: Arc<dyn Store>,
        album: &Album,
        (side, track): (usize, usize),
        offset: u64,
        gains: &Gains,
    ) -> Result<Self> {
        let side = album.sides.get(side).context("no such side")?;
        let track = side.tracks.get(track).context("no such track")?;
        let sound = track.sound.unwrap_or(album.sound);
        let data = (track.end - track.start) * FRAME_BYTES;
        let header = [
            b"RIFF".as_slice(),
            &u32::try_from(Self::HEADER - 8 + data)?.to_le_bytes(),
            b"WAVEfmt ",
            &16u32.to_le_bytes(),
            &1u16.to_le_bytes(),
            &2u16.to_le_bytes(),
            &side.rate.to_le_bytes(),
            &(side.rate * FRAME_BYTES as u32).to_le_bytes(),
            &(FRAME_BYTES as u16).to_le_bytes(),
            &16u16.to_le_bytes(),
            b"data",
            &u32::try_from(data)?.to_le_bytes(),
        ]
        .concat();
        let asked = offset.saturating_sub(Self::HEADER).min(data);
        let at = track.start + asked / FRAME_BYTES;
        let next = at
            .saturating_sub(PREROLL_SECONDS * u64::from(side.rate))
            .max(track.start);
        Ok(Self {
            gain: sound.normalise.then(|| album_gain(&store, album, gains)),
            store,
            album: album.id.clone(),
            file: side.file.clone(),
            rate: side.rate,
            sound,
            next,
            end: track.end,
            processor: Processor::new(side.rate, &sound),
            header: header[offset.min(Self::HEADER) as usize..].to_vec(),
            skip: usize::try_from((at - next) * FRAME_BYTES + asked % FRAME_BYTES)?,
            length: Self::HEADER + data,
        })
    }

    /// Only what declick removes from the track, before any of it is read.
    pub fn removed_clicks(self) -> Self {
        Self {
            processor: Processor::removed_clicks(self.rate, &self.sound),
            gain: None,
            ..self
        }
    }

    /// The whole file's, wherever reading started.
    pub fn length(&self) -> u64 {
        self.length
    }

    /// The next bytes, none once the track is read: the normalising gain applies from the block after it is
    /// measured.
    pub fn read(&mut self) -> Result<Vec<u8>> {
        let mut bytes = std::mem::take(&mut self.header);
        let mut frames = Vec::new();
        let mut out = Vec::new();
        while bytes.is_empty() && self.next < self.end {
            let length = (u64::from(self.rate) / BLOCKS_PER_SECOND).min(self.end - self.next);
            frames.clear();
            (self.store).read(&self.album, &self.file, self.next, length, &mut |chunk| {
                frames.extend_from_slice(chunk)
            })?;
            self.next += length;
            if let Some(gain) = self.gain.as_deref().and_then(Gain::get) {
                self.processor
                    .set_gain(gain.clone().map_err(anyhow::Error::msg)?);
            }
            out.clear();
            self.processor.process(&frames, &mut out);
            if self.next == self.end {
                self.processor.finish(&mut out);
            }
            let samples = out.as_flattened().iter();
            let pcm =
                samples.flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
            let skipped = self.skip.min(out.len() * FRAME_BYTES as usize);
            bytes.extend(pcm.skip(skipped));
            self.skip -= skipped;
        }
        Ok(bytes)
    }
}

struct Reader {
    frames: Producer<[f32; 2]>,
    stop: Arc<AtomicBool>,
    pushed: Arc<AtomicU64>,
    read: Arc<AtomicBool>,
    resampler: Linear,
}

impl Reader {
    /// Every track normalised shares the album's gain, applied from the block after it is measured.
    fn run(&mut self, feed: &Feed) -> Result<()> {
        let rate = feed.album.sides[feed.side].rate;
        let stop = Arc::clone(&self.stop);
        let stretches = feed.stretches();
        let sound = |track: Option<&Track>| track.and_then(|t| t.sound).unwrap_or(feed.album.sound);
        let normalised = |track: Option<&Track>| {
            feed.processed && !feed.clicks && track.is_some() && sound(track).normalise
        };
        let gain = (stretches.iter().any(|&(_, track)| normalised(track)))
            .then(|| album_gain(&feed.store, &feed.album, &feed.gains));
        for (range, track) in &stretches {
            let gain = gain.as_deref().filter(|_| normalised(*track));
            let mut processor = (feed.processed).then(|| match feed.clicks {
                true => Processor::removed_clicks(rate, &sound(*track)),
                false => Processor::new(rate, &sound(*track)),
            });
            let mut out = Vec::new();
            feed.read(range.clone(), &stop, &mut |frames| match &mut processor {
                Some(processor) => {
                    if let Some(gain) = gain.and_then(Gain::get) {
                        processor.set_gain(gain.clone().map_err(anyhow::Error::msg)?);
                    }
                    out.clear();
                    processor.process(frames, &mut out);
                    self.push(&out);
                    Ok(())
                }
                None => {
                    self.push(frames);
                    Ok(())
                }
            })?;
            if let Some(processor) = &mut processor {
                out.clear();
                processor.finish(&mut out);
                self.push(&out);
            }
        }
        (self.read).store(!stop.load(Ordering::Relaxed), Ordering::Relaxed);
        Ok(())
    }

    /// Waits for the output to make room, unless playback stops.
    fn push(&mut self, frames: &[[f32; 2]]) {
        let converted = self.resampler.convert(frames);
        let mut rest = converted.as_deref().unwrap_or(frames);
        while !rest.is_empty() && !self.stop.load(Ordering::Relaxed) {
            let room = rest.len().min(self.frames.slots());
            if room == 0 {
                threads::sleep(Duration::from_millis(5));
                continue;
            }
            let (now, later) = rest.split_at(room);
            (self.frames.write_chunk_uninit(room).unwrap()).fill_from_iter(now.iter().copied());
            (self.pushed).fetch_add(room as u64, Ordering::Release);
            rest = later;
        }
    }
}

/// Converts the take to the output's rate when the output cannot play it: linear interpolation is enough to
/// listen through, and the export never goes through it.
struct Linear {
    /// Take frames per output frame.
    step: f64,
    /// The next output frame's place, in take frames from the block's first: −1 is the last block's last frame.
    at: f64,
    last: Option<[f32; 2]>,
}

impl Linear {
    fn new(from: u32, to: u32) -> Self {
        Self {
            step: f64::from(from) / f64::from(to),
            at: 0.0,
            last: None,
        }
    }

    /// `None` when the rates are the same.
    fn convert(&mut self, frames: &[[f32; 2]]) -> Option<Vec<[f32; 2]>> {
        if self.step == 1.0 {
            return None;
        }
        let (Some(&first), Some(&last)) = (frames.first(), frames.last()) else {
            return Some(Vec::new());
        };
        let before = self.last.unwrap_or(first);
        let frame = |i: f64| if i < 0.0 { before } else { frames[i as usize] };
        let mut out = Vec::new();
        while self.at < (frames.len() - 1) as f64 {
            let i = self.at.floor();
            let (a, b, w) = (frame(i), frame(i + 1.0), (self.at - i) as f32);
            out.push([0, 1].map(|c| a[c] + w * (b[c] - a[c])));
            self.at += self.step;
        }
        self.at -= frames.len() as f64;
        self.last = Some(last);
        Some(out)
    }
}
