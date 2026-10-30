//! Playing a side's take, raw or through the chain its tracks are exported with.

use std::any::Any;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{Result, anyhow};
use rtrb::Producer;

use crate::album::{Album, Track};
use crate::loudness;
use crate::ports::Store;
use crate::sound::{Processor, normalising_gain};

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

/// Normalising gains measured, by track and sound: switching between raw and processed must not measure again.
pub(crate) type Gains = Mutex<HashMap<String, f32>>;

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
        playing.reader = Some(std::thread::spawn(move || reader.run(&self)));
        playing
    }

    /// Hands `range` of the take to `f` a block at a time, until it is read or playback stops.
    fn read(
        &self,
        range: Range<u64>,
        stop: &AtomicBool,
        f: &mut dyn FnMut(&[[f32; 2]]),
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
            f(&frames);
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

    /// The album's normalising gain, measured as export does, wherever playback starts.
    fn gain(&self, stop: &AtomicBool) -> Result<f32> {
        let sound = |track: &Track| track.sound.unwrap_or(self.album.sound);
        let tracks: Vec<_> = (self.album.sides.iter())
            .flat_map(|side| side.tracks.iter().map(move |track| (side, track)))
            .filter(|(_, track)| sound(track).normalise)
            .collect();
        let key = format!(
            "{}{:?}",
            self.album.id,
            (tracks.iter())
                .map(|(side, t)| (&side.file, t.start, t.end, sound(t)))
                .collect::<Vec<_>>()
        );
        if let Some(&gain) = self.gains.lock().unwrap().get(&key) {
            return Ok(gain);
        }
        let peaks = std::thread::scope(|scope| {
            let measures: Vec<_> = (tracks.iter())
                .map(|&(side, track)| {
                    scope.spawn(move || {
                        let (store, range) = (self.store.as_ref(), track.start..track.end);
                        let sound = sound(track);
                        loudness::processed(
                            store,
                            &self.album.id,
                            &side.file,
                            side.rate,
                            range,
                            &sound,
                            stop,
                        )
                    })
                })
                .collect();
            (measures.into_iter())
                .map(|m| Ok(m.join().unwrap()?.peak))
                .collect::<Result<Vec<_>>>()
        })?;
        let gain = normalising_gain(peaks.into_iter().fold(0.0, f32::max));
        if !stop.load(Ordering::Relaxed) {
            self.gains.lock().unwrap().insert(key, gain);
        }
        Ok(gain)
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
    /// The album's gain is measured before the first track plays: every track normalised shares it.
    fn run(&mut self, feed: &Feed) -> Result<()> {
        let rate = feed.album.sides[feed.side].rate;
        let stop = Arc::clone(&self.stop);
        let stretches = feed.stretches();
        let sound = |track: Option<&Track>| track.and_then(|t| t.sound).unwrap_or(feed.album.sound);
        let normalised =
            |track: Option<&Track>| feed.processed && track.is_some() && sound(track).normalise;
        let gain = match stretches.iter().any(|&(_, track)| normalised(track)) {
            true => feed.gain(&stop)?,
            false => 1.0,
        };
        for (range, track) in &stretches {
            let gain = if normalised(*track) { gain } else { 1.0 };
            let mut processor =
                (feed.processed).then(|| Processor::new(rate, &sound(*track)).with_gain(gain));
            let mut out = Vec::new();
            feed.read(range.clone(), &stop, &mut |frames| match &mut processor {
                Some(processor) => {
                    out.clear();
                    processor.process(frames, &mut out);
                    self.push(&out);
                }
                None => self.push(frames),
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
                std::thread::sleep(Duration::from_millis(5));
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
