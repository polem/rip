use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use rip_core::inputs::stereo;
use rip_core::ports::{Capture, Glitches, Input, Opened, Store, TakeWriter};
use rip_core::{Album, Export, Level, Reading, ReleaseTrack, Ripper, Status, StopReason, Track};
use rtrb::Producer;

const RATE: u32 = 1000;

/// A six-channel interface whose every frame is `frames`' next, once, from when `playing`.
struct Interface {
    frames: Vec<[f32; 6]>,
    playing: Arc<AtomicBool>,
}

impl Capture for Interface {
    fn inputs(&self) -> Result<Vec<Input>> {
        unreachable!()
    }

    fn open(
        &self,
        _: Option<&str>,
        pair: usize,
        _: Option<u32>,
        mut producer: Producer<[f32; 2]>,
        _: Arc<AtomicBool>,
        _: Arc<Glitches>,
    ) -> Result<Opened> {
        let frames = self.frames.clone();
        let playing = Arc::clone(&self.playing);
        let pusher = std::thread::spawn(move || {
            while !playing.load(Ordering::Acquire) {
                std::thread::yield_now();
            }
            for frame in frames {
                while producer.push(stereo(&frame, pair)).is_err() {
                    std::thread::yield_now();
                }
            }
        });
        Ok(Opened {
            rate: RATE,
            stream: Box::new(Joined(Some(pusher))),
        })
    }
}

struct Joined(Option<std::thread::JoinHandle<()>>);

impl Drop for Joined {
    fn drop(&mut self) {
        self.0.take().unwrap().join().unwrap();
    }
}

/// One album, its takes' frames kept in `take`.
#[derive(Default)]
struct Memory {
    album: Mutex<Album>,
    take: Arc<Mutex<Vec<[f32; 2]>>>,
}

struct MemoryTake(Arc<Mutex<Vec<[f32; 2]>>>);

impl TakeWriter for MemoryTake {
    fn write(&mut self, frames: &[[f32; 2]], _: &[Level]) -> Result<()> {
        self.0.lock().unwrap().extend_from_slice(frames);
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<()> {
        Ok(())
    }
}

impl Store for Memory {
    fn albums(&self) -> Result<Vec<Album>> {
        Ok(vec![self.album.lock().unwrap().clone()])
    }

    fn album(&self, _: &str) -> Result<Album> {
        Ok(self.album.lock().unwrap().clone())
    }

    fn save(&self, album: &Album) -> Result<()> {
        *self.album.lock().unwrap() = album.clone();
        Ok(())
    }

    fn delete(&self, _: &str) -> Result<()> {
        unreachable!()
    }

    fn record(&self, _: &str, _: &str, _: u32) -> Result<Box<dyn TakeWriter>> {
        Ok(Box::new(MemoryTake(Arc::clone(&self.take))))
    }

    fn levels(&self, _: &str, _: &str) -> Result<Vec<Level>> {
        unreachable!()
    }

    fn take_frames(&self, _: &str, _: &str) -> Result<u64> {
        unreachable!()
    }

    fn read(
        &self,
        _: &str,
        _: &str,
        start: u64,
        frames: u64,
        chunk: &mut dyn FnMut(&[[f32; 2]]),
    ) -> Result<()> {
        chunk(&self.take.lock().unwrap()[start as usize..(start + frames) as usize]);
        Ok(())
    }

    fn remove_take(&self, _: &str, _: &str) -> Result<()> {
        unreachable!()
    }

    fn export(&self, _: &str, _: &Export) -> Result<()> {
        unreachable!()
    }

    fn save_image(&self, _: &str, _: &str, _: &[u8]) -> Result<()> {
        unreachable!()
    }
}

/// Records `frames` from the pair `pair`: the status once they are all written or the recording stopped by itself,
/// the album, and the take.
fn record(frames: Vec<[f32; 6]>, pair: usize) -> (Status, Album, Vec<[f32; 2]>) {
    record_classified(frames, pair, &[])
}

/// Records `frames` as `record` does, the classifier having pushed `music`, a probability per second, beforehand.
fn record_classified(
    frames: Vec<[f32; 6]>,
    pair: usize,
    music: &[f32],
) -> (Status, Album, Vec<[f32; 2]>) {
    let count = frames.len() as u64;
    recording(frames, pair, music, false, count)
}

/// Records `frames` as `record_classified` does, waiting for the record to start when `auto_start`, until `count`
/// frames are written.
fn recording(
    frames: Vec<[f32; 6]>,
    pair: usize,
    music: &[f32],
    auto_start: bool,
    count: u64,
) -> (Status, Album, Vec<[f32; 2]>) {
    let store = Arc::new(Memory::default());
    let playing = Arc::new(AtomicBool::new(false));
    let interface = Interface {
        frames,
        playing: Arc::clone(&playing),
    };
    let ripper = Ripper::new(Arc::new(interface), store.clone(), Vec::new(), None).unwrap();
    ripper.set_auto_start(auto_start);
    ripper.start("1", None, pair).unwrap();
    for (second, &probability) in music.iter().enumerate() {
        ripper.push_music(second as f64 + 0.5, probability);
    }
    playing.store(true, Ordering::Release);
    let status = loop {
        let status = ripper.status();
        if status.frames == count || !status.recording {
            break status;
        }
        std::thread::yield_now();
    };
    let album = ripper.stop().unwrap();
    let take = store.take.lock().unwrap().clone();
    (status, album, take)
}

/// `seconds` of a level held at `level`.
fn held(seconds: f32, level: f32) -> Vec<[f32; 6]> {
    vec![[level; 6]; (seconds * RATE as f32) as usize]
}

/// `seconds` of a locked groove's noise at −60 dBFS, a click every turn at 33 rpm.
fn groove(seconds: f32) -> Vec<[f32; 6]> {
    clicking(seconds, 1800)
}

/// `seconds` of a groove's noise at −60 dBFS, a scratch every 2.5 s: no turn of a record.
fn scratched(seconds: f32) -> Vec<[f32; 6]> {
    clicking(seconds, 2500)
}

fn clicking(seconds: f32, every: usize) -> Vec<[f32; 6]> {
    (0..(seconds * RATE as f32) as usize)
        .map(|i| match i % every {
            900 => [0.5; 6],
            i if i % 2 == 0 => [0.001; 6],
            _ => [-0.001; 6],
        })
        .collect()
}

#[test]
fn a_recording_takes_the_channels_of_its_pair() {
    let (_, _, take) = record(vec![[0.0, 0.1, 0.2, 0.3, 0.4, 0.5]; 100], 2);

    assert_eq!(take, vec![[0.4, 0.5]; 100]);
}

#[test]
fn ten_seconds_below_minus_40_dbfs_are_reported_quiet() {
    let (status, _, _) = record(vec![[0.009; 6]; 10 * RATE as usize], 0);

    assert!(status.quiet);
}

#[test]
fn a_peak_above_minus_40_dbfs_in_the_last_ten_seconds_is_not_quiet() {
    let mut frames = vec![[0.009; 6]; 10 * RATE as usize];
    frames[500] = [0.5; 6];

    let (status, _, _) = record(frames, 0);

    assert!(!status.quiet);
}

#[test]
fn a_recording_stops_by_itself_after_twenty_seconds_of_silence_once_music_was_heard() {
    let frames = [held(40.0, 0.5), scratched(30.0), held(10.0, 0.5)].concat();

    let (status, _, take) = record(frames, 0);

    assert_eq!(status.stop_reason, Some(StopReason::Silence));
    assert!((60 * RATE..61 * RATE).contains(&(take.len() as u32)));
}

#[test]
fn a_recording_stops_by_itself_at_the_run_out_four_turns_into_its_locked_groove() {
    let frames = [held(40.0, 0.5), groove(30.0)].concat();

    let (status, _, take) = record(frames, 0);

    assert_eq!(status.stop_reason, Some(StopReason::LockedGroove));
    assert!((46 * RATE..49 * RATE).contains(&(take.len() as u32)));
}

#[test]
fn the_silence_before_the_needle_drops_never_stops_a_recording() {
    let frames = [groove(30.0), held(0.3, 0.5), groove(30.0), held(40.0, 0.5)].concat();

    let (status, _, take) = record(frames, 0);

    assert_eq!(status.stop_reason, None);
    assert_eq!(take.len(), 100_300);
}

#[test]
fn the_last_track_of_a_recording_stopped_on_silence_ends_half_a_second_after_the_music() {
    let frames = [held(40.0, 0.5), groove(30.0)].concat();

    let (_, album, _) = record(frames, 0);

    assert_eq!(album.sides[0].tracks.last().unwrap().end, 40_500);
}

#[test]
fn a_classified_recording_stops_twenty_seconds_into_its_lead_out_even_when_its_crackle_is_loud() {
    let frames = [held(40.0, 0.5), held(40.0, 0.05)].concat();
    let music = [vec![0.9; 40], vec![0.2; 40]].concat();

    let (status, _, take) = record_classified(frames, 0, &music);

    assert_eq!(status.stop_reason, Some(StopReason::Silence));
    assert!((58 * RATE..61 * RATE).contains(&(take.len() as u32)));
}

#[test]
fn a_classified_recording_keeps_on_through_a_silent_passage_heard_as_music() {
    let frames = [held(40.0, 0.5), groove(30.0), held(10.0, 0.5)].concat();

    let (status, _, take) = record_classified(frames, 0, &[0.9; 80]);

    assert_eq!(status.stop_reason, None);
    assert_eq!(take.len(), 80_000);
}

#[test]
fn an_armed_recording_starts_at_the_needle_drop_with_the_ten_seconds_before() {
    let before = groove(30.3);
    let frames = [before.clone(), held(40.0, 0.5)].concat();

    let (_, album, take) = recording(frames, 0, &[], true, 50_300);

    assert_eq!(take[..10_300], stereo_of(&before[20_000..]));
    assert_eq!(album.sides[0].tracks[0].start, 9_800);
}

fn stereo_of(frames: &[[f32; 6]]) -> Vec<[f32; 2]> {
    frames.iter().map(|f| stereo(f, 0)).collect()
}

/// Records `frames` into `album` until `shown` tracks are shown live: those, and the album once stopped.
fn record_live(frames: Vec<[f32; 6]>, album: Album, shown: usize) -> (Vec<Track>, Album) {
    let store = Arc::new(Memory {
        album: Mutex::new(album),
        ..Memory::default()
    });
    let interface = Interface {
        frames,
        playing: Arc::new(AtomicBool::new(true)),
    };
    let ripper = Ripper::new(Arc::new(interface), store, Vec::new(), None).unwrap();
    ripper.start("1", None, 0).unwrap();
    let live = loop {
        let tracks = ripper.status().tracks;
        if tracks.len() == shown {
            break tracks;
        }
        std::thread::yield_now();
    };
    (live, ripper.stop().unwrap())
}

/// Three songs between a lead-in and a locked groove, which ends the recording.
fn three_songs() -> Vec<[f32; 6]> {
    [
        groove(2.0),
        held(40.0, 0.5),
        groove(3.0),
        held(50.0, 0.5),
        groove(4.0),
        held(45.0, 0.5),
        groove(30.0),
    ]
    .concat()
}

#[test]
fn the_tracks_found_while_recording_are_cut_where_the_whole_side_is() {
    let (live, album) = record_live(three_songs(), Album::default(), 3);

    let tracks = &album.sides[0].tracks;
    assert_eq!(live[..2], tracks[..2]);
    assert_eq!(live[2].start, tracks[2].start);
}

#[test]
fn the_tracks_found_while_recording_are_named_after_the_sleeve_by_position() {
    let named = |position: &str, title: &str| ReleaseTrack {
        position: position.to_string(),
        title: title.to_string(),
        ..ReleaseTrack::default()
    };
    let album = Album {
        reading: Reading {
            tracks: vec![named("A1", "One"), named("A2", "Two"), named("A3", "Three")],
            ..Reading::default()
        },
        ..Album::default()
    };

    let (live, _) = record_live(three_songs(), album, 3);

    let titles: Vec<_> = live.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, ["One", "Two", "Three"]);
}
