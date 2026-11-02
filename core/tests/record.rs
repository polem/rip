use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use rip_core::inputs::stereo;
use rip_core::ports::{Capture, Glitches, Input, Opened, Store, TakeWriter};
use rip_core::ripper::SilenceStop;
use rip_core::{
    Album, Export, Level, LevelAdvice, Reading, ReleaseTrack, Ripper, Second, Side, Status,
    StopReason, Track,
};
use rtrb::Producer;

const RATE: u32 = 1000;

/// A six-channel interface at `rate` whose every frame is `frames`' next, once, from when `playing` until `played`:
/// then `rest`'s, once the writer `drained` the frames and the test `resumed`.
#[derive(Default)]
struct Interface {
    rate: u32,
    frames: Vec<[f32; 6]>,
    playing: Arc<AtomicBool>,
    played: Arc<AtomicBool>,
    rest: Vec<[f32; 6]>,
    drained: Arc<AtomicBool>,
    resumed: Arc<AtomicBool>,
    /// The inputs opened, in turn.
    opened: Mutex<Vec<Option<String>>>,
    /// Unplugged once its frames are pushed.
    unplug: bool,
}

impl Capture for Interface {
    fn inputs(&self) -> Result<Vec<Input>> {
        unreachable!()
    }

    fn open(
        &self,
        input: Option<&str>,
        pair: usize,
        _: Option<u32>,
        mut producer: Producer<[f32; 2]>,
        _: Arc<AtomicBool>,
        glitches: Arc<Glitches>,
    ) -> Result<Opened> {
        let unplug = self.unplug;
        self.opened.lock().unwrap().push(input.map(str::to_string));
        let (frames, rest) = (self.frames.clone(), self.rest.clone());
        let playing = Arc::clone(&self.playing);
        let played = Arc::clone(&self.played);
        let (drained, resumed) = (Arc::clone(&self.drained), Arc::clone(&self.resumed));
        let pusher = std::thread::spawn(move || {
            while !playing.load(Ordering::Acquire) {
                std::thread::yield_now();
            }
            let push = |producer: &mut Producer<[f32; 2]>, frames: Vec<[f32; 6]>| {
                for frame in frames {
                    while producer.push(stereo(&frame, pair)).is_err() {
                        std::thread::yield_now();
                    }
                }
            };
            push(&mut producer, frames);
            if !rest.is_empty() {
                while producer.slots() < producer.buffer().capacity() {
                    std::thread::yield_now();
                }
                drained.store(true, Ordering::Release);
                while !resumed.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
                push(&mut producer, rest);
            }
            played.store(true, Ordering::Release);
            if unplug {
                glitches.unplugged.store(true, Ordering::Release);
            }
        });
        Ok(Opened {
            rate: self.rate,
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
    log: Mutex<Vec<Second>>,
    /// The file the log was kept beside.
    logged: Mutex<String>,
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

    fn export(&self, _: &str, _: &Export, _: &mut dyn FnMut(f32)) -> Result<()> {
        unreachable!()
    }

    fn remove_image(&self, _: &str, _: &str) -> Result<()> {
        Ok(())
    }

    fn save_image(&self, _: &str, _: &str, _: &[u8]) -> Result<()> {
        unreachable!()
    }

    fn save_log(&self, _: &str, file: &str, log: &[Second]) -> Result<()> {
        *self.log.lock().unwrap() = log.to_vec();
        *self.logged.lock().unwrap() = file.to_string();
        Ok(())
    }

    fn collection(&self) -> Result<Vec<rip_core::Candidate>> {
        unreachable!()
    }

    fn save_collection(&self, _: &[rip_core::Candidate]) -> Result<()> {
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
    let (status, album, take, _) = recording_at(RATE, frames, pair, music, auto_start, Some(count));
    (status, album, take)
}

/// Records `frames` at `rate` as `recording` does, until `count` frames are written or, when `None`, all are
/// played: its log too.
fn recording_at(
    rate: u32,
    frames: Vec<[f32; 6]>,
    pair: usize,
    music: &[f32],
    auto_start: bool,
    count: Option<u64>,
) -> (Status, Album, Vec<[f32; 2]>, Vec<Second>) {
    let store = Arc::new(Memory::default());
    let playing = Arc::new(AtomicBool::new(false));
    let played = Arc::new(AtomicBool::new(false));
    let interface = Interface {
        rate,
        frames,
        playing: Arc::clone(&playing),
        played: Arc::clone(&played),
        ..Interface::default()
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
        let done = count.map_or(played.load(Ordering::Acquire), |c| status.frames == c);
        if done || !status.recording {
            break status;
        }
        std::thread::yield_now();
    };
    let album = ripper.stop().unwrap();
    let take = store.take.lock().unwrap().clone();
    let log = store.log.lock().unwrap().clone();
    (status, album, take, log)
}

/// `seconds` of a tone at half the rate, its samples `level` and `-level` in turn.
fn held(seconds: f32, level: f32) -> Vec<[f32; 6]> {
    (0..(seconds * RATE as f32) as usize)
        .map(|i| [if i % 2 == 0 { level } else { -level }; 6])
        .collect()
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
fn a_recording_never_stopping_on_silence_still_stops_at_its_locked_groove() {
    let frames = [held(40.0, 0.5), groove(30.0)].concat();
    let count = frames.len() as u64;
    let interface = Interface {
        rate: RATE,
        frames,
        playing: Arc::new(AtomicBool::new(true)),
        ..Interface::default()
    };
    let store = Arc::new(Memory::default());
    let ripper = Ripper::new(Arc::new(interface), store, Vec::new(), None).unwrap();
    ripper.set_stop_after_silence(0);
    ripper.start("1", None, 0).unwrap();
    let status = loop {
        let status = ripper.status();
        if !status.recording || status.frames == count {
            break status;
        }
        std::thread::yield_now();
    };
    ripper.stop().unwrap();

    assert_eq!(status.stop_reason, Some(StopReason::LockedGroove));
}

#[test]
fn a_recording_stops_by_itself_on_the_frames_its_unplugged_input_gave() {
    let store = Arc::new(Memory::default());
    let interface = Interface {
        rate: RATE,
        frames: held(3.0, 0.5),
        playing: Arc::new(AtomicBool::new(true)),
        unplug: true,
        ..Interface::default()
    };
    let ripper = Ripper::new(Arc::new(interface), store.clone(), Vec::new(), None).unwrap();
    ripper.start("1", None, 0).unwrap();
    while ripper.status().recording {
        std::thread::yield_now();
    }
    let status = ripper.status();
    ripper.stop().unwrap();

    assert_eq!(status.stop_reason, Some(StopReason::Unplugged));
    assert_eq!(store.take.lock().unwrap().len(), 3 * RATE as usize);
}

#[test]
fn the_silence_before_the_needle_drops_never_stops_a_recording() {
    let frames = [groove(30.0), held(0.3, 0.5), groove(30.0), held(40.0, 0.5)].concat();

    let (status, _, take) = record(frames, 0);

    assert_eq!(status.stop_reason, None);
    assert_eq!(take.len(), 100_300);
}

#[test]
fn the_last_track_of_a_recording_ends_half_a_second_after_its_last_sound() {
    let frames = [held(40.0, 0.5), scratched(30.0)].concat();

    let (_, album, _) = record(frames, 0);

    assert_eq!(album.sides[0].tracks.last().unwrap().end, 40_550);
}

#[test]
fn the_last_track_of_a_recording_never_reaches_into_its_locked_groove() {
    let frames = [held(40.0, 0.5), groove(30.0)].concat();

    let (_, album, _) = record(frames, 0);

    assert!(album.sides[0].tracks.last().unwrap().end <= 40_100);
}

#[test]
fn a_classified_recording_stops_twenty_seconds_into_its_crackling_lead_out() {
    let frames = [held(40.0, 0.5), scratched(40.0)].concat();
    let music = [vec![0.9; 40], vec![0.2; 40]].concat();

    let (status, _, take) = record_classified(frames, 0, &music);

    assert_eq!(status.stop_reason, Some(StopReason::Silence));
    assert!((58 * RATE..61 * RATE).contains(&(take.len() as u32)));
}

#[test]
fn a_classified_recording_keeps_on_through_a_beat_the_classifier_hears_as_no_music() {
    let frames = [held(40.0, 0.5), held(30.0, 0.05), held(10.0, 0.5)].concat();
    let music = [vec![0.9; 40], vec![0.2; 30], vec![0.9; 10]].concat();

    let (status, _, take) = record_classified(frames, 0, &music);

    assert_eq!(status.stop_reason, None);
    assert_eq!(take.len(), 80_000);
}

#[test]
fn a_classified_recording_keeps_on_through_a_silent_passage_heard_as_music() {
    let frames = [held(40.0, 0.5), groove(30.0), held(10.0, 0.5)].concat();

    let (status, _, take) = record_classified(frames, 0, &[0.9; 80]);

    assert_eq!(status.stop_reason, None);
    assert_eq!(take.len(), 80_000);
}

/// `seconds` at `rate` of a groove's noise at −60 dBFS, a click every `turn` seconds.
fn groove_at(rate: u32, seconds: f32, turn: f32) -> Vec<[f32; 6]> {
    let turn = (turn * rate as f32).round() as usize;
    (0..(seconds * rate as f32) as usize)
        .map(|i| match i % turn {
            0 => [0.5; 6],
            i if i % 2 == 0 => [0.001; 6],
            _ => [-0.001; 6],
        })
        .collect()
}

/// `seconds` of white noise peaking at `amplitude`: surface noise when faint, music when loud.
fn noise(seconds: f32, amplitude: f32) -> Vec<[f32; 6]> {
    let mut state = 0x2545_f491_u32;
    (0..(seconds * RATE as f32) as usize)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            [amplitude * (state as f32 / u32::MAX as f32 * 2.0 - 1.0); 6]
        })
        .collect()
}

/// `frames` with a pop, two samples at −6 dBFS, every three seconds.
fn popped(mut frames: Vec<[f32; 6]>) -> Vec<[f32; 6]> {
    for pop in (1500..frames.len() - 1).step_by(3 * RATE as usize) {
        frames[pop] = [0.5; 6];
        frames[pop + 1] = [-0.5; 6];
    }
    frames
}

/// `seconds` of an idle input's 50 Hz mains hum at −68 dBFS.
fn hum(seconds: f32) -> Vec<[f32; 6]> {
    sine(seconds, 50.0, 0.0004)
}

fn sine(seconds: f32, hz: f32, amplitude: f32) -> Vec<[f32; 6]> {
    (0..(seconds * RATE as f32) as usize)
        .map(|i| [amplitude * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin(); 6])
        .collect()
}

/// Why the log says the recording stopped.
fn stopped(log: &[Second]) -> &str {
    log.iter()
        .rev()
        .find_map(|s| s.decision.as_deref())
        .unwrap()
}

/// When the log says the recording started, in seconds of its input.
fn started(log: &[Second]) -> Option<u32> {
    let start = |s: &&Second| {
        s.decision
            .as_deref()
            .is_some_and(|d| d.starts_with("start"))
    };
    log.iter().find(start).map(|s| s.time)
}

#[test]
fn quiet_pops_before_the_music_never_start_an_armed_recording() {
    let (_, album, _, log) = recording_at(RATE, popped(noise(30.0, 0.003)), 0, &[], true, None);

    assert!(album.sides.is_empty());
    assert_eq!(started(&log), None);
    assert_eq!(stopped(&log), "stop: by the user");
}

#[test]
fn a_needle_drop_starts_an_armed_recording_by_the_music_with_its_onset_and_the_seconds_before() {
    let surface = || popped(noise(4.0, 0.003));
    let thump = sine(0.3, 15.0, 0.5);
    let music = noise(20.0, 0.2);
    let frames = [hum(6.0), thump, surface(), music.clone()].concat();

    let (_, album, take, log) = recording_at(RATE, frames, 0, &[], true, None);

    assert!(started(&log).unwrap() <= 12);
    assert_eq!(take[take.len() - music.len()..], stereo_of(&music));
    assert!(take.len() >= music.len() + 4300);
    assert_eq!(album.sides.len(), 1);
}

#[test]
fn an_armed_recording_on_surface_noise_starts_within_two_and_a_half_seconds_of_the_music() {
    let frames = [popped(noise(20.0, 0.003)), noise(20.0, 0.2)].concat();

    let (_, _, take, log) = recording_at(RATE, frames, 0, &[], true, None);

    assert!((20..=22).contains(&started(&log).unwrap()));
    assert!(take.len() >= 28 * RATE as usize);
}

#[test]
fn an_idle_inputs_hum_heard_as_half_a_chance_of_music_never_starts_an_armed_recording() {
    let (_, album, _, log) = recording_at(RATE, hum(20.0), 0, &[0.5; 20], true, None);

    assert!(album.sides.is_empty());
    assert_eq!(started(&log), None);
}

#[test]
fn music_the_classifier_is_sure_of_starts_an_armed_recording_on_a_quiet_input() {
    let (_, album, _, log) = recording_at(RATE, hum(20.0), 0, &[0.9; 20], true, None);

    assert_eq!(album.sides.len(), 1);
    let decision = log.iter().find_map(|s| s.decision.as_deref()).unwrap();
    assert!(decision.starts_with("start: music by the classifier"));
}

/// A kick every 0.984 s over surface noise: the intro of the iPhone's take of 2026-10-30 15:09.
fn beat_only_intro(seconds: f32) -> Vec<[f32; 6]> {
    let mut frames = noise(seconds, 0.01);
    for kick in (0..frames.len()).step_by(984) {
        for (i, frame) in frames[kick..].iter_mut().take(60).enumerate() {
            *frame = [0.15 * (std::f32::consts::TAU * i as f32 / 12.0).sin(); 6];
        }
    }
    frames
}

#[test]
fn a_beat_only_intro_after_an_idle_inputs_hum_never_stops_a_recording() {
    // The classifier's probabilities in that take: about half for the hum, then below 0.44 for the intro, which it
    // ended on 20 s of silence.
    let music = [
        0.472, 0.472, 0.523, 0.517, 0.511, 0.215, 0.149, 0.078, 0.156, 0.111, 0.154, 0.016, 0.048,
        0.161, 0.111, 0.366, 0.199, 0.114, 0.432, 0.238, 0.294, 0.149, 0.356, 0.186, 0.2, 0.2, 0.2,
        0.2, 0.2, 0.2,
    ];
    let frames = [hum(6.0), beat_only_intro(24.0)].concat();

    let (_, album, _, log) = recording_at(RATE, frames, 0, &music, true, None);

    assert_eq!(stopped(&log), "stop: by the user");
    assert_eq!(album.sides.len(), 1);
}

/// Twenty seconds of music at `rate` then its locked groove at 33 rpm, 1 % fast: the take's length in seconds, and
/// why the recording stopped by its log.
fn run_out_at(rate: u32) -> (f32, String) {
    let music = (0..20 * rate as usize)
        .map(|i| [if i % 2 == 0 { 0.5 } else { -0.5 }; 6])
        .collect();
    let frames = [music, groove_at(rate, 10.0, 1.8 / 1.01)].concat();

    let (_, _, take, log) = recording_at(rate, frames, 0, &[], false, None);

    (take.len() as f32 / rate as f32, stopped(&log).to_string())
}

#[test]
fn a_recording_at_48_khz_stops_at_its_locked_groove_as_it_comes() {
    let (seconds, why) = run_out_at(48_000);

    assert_eq!(why, "stop: locked groove since 20.1 s into the take");
    assert!((26.0..30.0).contains(&seconds), "{seconds}");
}

#[test]
fn a_recording_at_44_1_khz_stops_at_its_locked_groove_as_it_comes() {
    let (seconds, why) = run_out_at(44_100);

    assert_eq!(why, "stop: locked groove since 20.1 s into the take");
    assert!((26.0..30.0).contains(&seconds), "{seconds}");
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
        rate: RATE,
        frames,
        playing: Arc::new(AtomicBool::new(true)),
        ..Interface::default()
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
fn a_new_side_takes_the_next_letter_after_a_wav_side() {
    let album = Album {
        sides: vec![Side {
            file: "side-a.wav".to_string(),
            rate: RATE,
            frames: 1,
            tracks: Vec::new(),
            speed: None,
            music: Vec::new(),
        }],
        ..Album::default()
    };

    let (_, album) = record_live(three_songs(), album, 3);

    assert_eq!(album.sides[1].file, "side-b.flac");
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

#[test]
fn peaks_over_minus_3_dbfs_are_too_hot() {
    let (status, _, _) = record(held(12.0, 0.8), 0);

    assert_eq!(status.level_advice, Some(LevelAdvice::Hot));
}

#[test]
fn music_peaking_around_minus_12_dbfs_is_a_good_level() {
    let (status, _, _) = record(held(12.0, 0.25), 0);

    assert_eq!(status.level_advice, Some(LevelAdvice::Good));
}

#[test]
fn ten_seconds_of_sound_below_minus_30_dbfs_are_too_low() {
    let (status, _, _) = record(held(12.0, 0.01), 0);

    assert_eq!(status.level_advice, Some(LevelAdvice::Low));
}

#[test]
fn a_kick_only_intro_after_the_needle_drop_starts_within_one_and_a_half_seconds_of_the_drop() {
    // The needle drops at 6.5 s: the log's second 7 holds 0.5 to 1.5 s after it.
    let frames = [hum(6.5), beat_only_intro(20.0)].concat();

    let (_, album, take, log) = recording_at(RATE, frames, 0, &[0.2; 27], true, None);

    assert_eq!(started(&log), Some(7));
    assert_eq!(album.sides.len(), 1);
    assert!(take.len() >= 26 * RATE as usize);
}

#[test]
fn a_two_tenths_of_a_second_knock_never_starts_an_armed_recording() {
    let frames = [hum(5.0), sine(0.2, 30.0, 0.3), hum(10.0)].concat();

    let (_, album, _, log) = recording_at(RATE, frames, 0, &[], true, None);

    assert!(album.sides.is_empty());
    assert_eq!(started(&log), None);
}

#[test]
fn arming_in_the_middle_of_the_music_starts_at_once_with_all_it_heard() {
    let (_, _, take, log) = recording_at(RATE, noise(20.0, 0.2), 0, &[], true, None);

    assert!(started(&log).unwrap() <= 2);
    assert!(log.iter().any(|s| {
        s.decision
            .as_deref()
            .is_some_and(|d| d.starts_with("start: playing as armed"))
    }));
    assert_eq!(take.len(), 20 * RATE as usize);
}

#[test]
fn record_now_starts_an_armed_recording_with_what_it_heard_before() {
    let store = Arc::new(Memory::default());
    let interface = Interface {
        rate: RATE,
        frames: hum(5.0),
        rest: hum(3.0),
        playing: Arc::new(AtomicBool::new(true)),
        ..Interface::default()
    };
    let (drained, resumed) = (
        Arc::clone(&interface.drained),
        Arc::clone(&interface.resumed),
    );
    let ripper = Ripper::new(Arc::new(interface), store.clone(), Vec::new(), None).unwrap();
    ripper.set_auto_start(true);
    ripper.start("1", None, 0).unwrap();
    while !drained.load(Ordering::Acquire) {
        std::thread::yield_now();
    }

    ripper.begin();
    resumed.store(true, Ordering::Release);
    while ripper.status().frames < 8 * RATE as u64 {
        std::thread::yield_now();
    }
    let album = ripper.stop().unwrap();

    assert_eq!(album.sides.len(), 1);
    assert_eq!(store.take.lock().unwrap().len(), 8 * RATE as usize);
}

#[test]
fn disarming_leaves_no_side_and_keeps_what_arming_heard_in_its_own_log() {
    let store = Arc::new(Memory::default());
    let interface = Interface {
        rate: RATE,
        frames: hum(3.0),
        playing: Arc::new(AtomicBool::new(true)),
        ..Interface::default()
    };
    let played = Arc::clone(&interface.played);
    let ripper = Ripper::new(Arc::new(interface), store.clone(), Vec::new(), None).unwrap();
    ripper.set_auto_start(true);
    ripper.start("1", None, 0).unwrap();
    while !played.load(Ordering::Acquire) {
        std::thread::yield_now();
    }

    ripper.disarm().unwrap();

    assert!(store.album.lock().unwrap().sides.is_empty());
    assert!(store.logged.lock().unwrap().starts_with("armed-"));
    assert_eq!(stopped(&store.log.lock().unwrap()), "stop: by the user");
}

#[test]
fn disarming_with_no_input_open_is_no_failure() {
    let ripper = Ripper::new(
        Arc::new(Interface::default()),
        Arc::new(Memory::default()),
        Vec::new(),
        None,
    )
    .unwrap();

    assert!(ripper.disarm().is_ok());
}

#[test]
fn an_armed_recording_disarmed_arms_again_on_another_input() {
    let interface = Arc::new(Interface {
        rate: RATE,
        playing: Arc::new(AtomicBool::new(true)),
        ..Interface::default()
    });
    let ripper = Ripper::new(
        interface.clone(),
        Arc::new(Memory::default()),
        Vec::new(),
        None,
    )
    .unwrap();
    ripper.set_auto_start(true);
    ripper.start("1", Some("first"), 0).unwrap();

    ripper.disarm().unwrap();
    ripper.start("1", Some("second"), 0).unwrap();

    assert!(ripper.status().armed);
    let opened = interface.opened.lock().unwrap().clone();
    assert_eq!(
        opened,
        [Some("first".to_string()), Some("second".to_string())]
    );
}

#[test]
fn an_armed_input_at_digital_silence_for_three_seconds_has_no_signal() {
    let interface = Interface {
        rate: RATE,
        frames: vec![[0.0; 6]; 4 * RATE as usize],
        rest: hum(0.1),
        playing: Arc::new(AtomicBool::new(true)),
        ..Interface::default()
    };
    let (drained, resumed) = (
        Arc::clone(&interface.drained),
        Arc::clone(&interface.resumed),
    );
    let ripper = Ripper::new(
        Arc::new(interface),
        Arc::new(Memory::default()),
        Vec::new(),
        None,
    )
    .unwrap();
    ripper.set_auto_start(true);
    ripper.start("1", None, 0).unwrap();
    while !drained.load(Ordering::Acquire) {
        std::thread::yield_now();
    }

    let status = ripper.status();
    resumed.store(true, Ordering::Release);
    assert!(status.no_signal);
}

#[test]
fn a_recording_keeps_every_frame_while_listening_and_playback_change_and_logs_its_gaps() {
    let store = Arc::new(Memory::default());
    let interface = Interface {
        rate: RATE,
        frames: hum(3.0),
        rest: hum(2.0),
        playing: Arc::new(AtomicBool::new(true)),
        ..Interface::default()
    };
    let (drained, resumed) = (
        Arc::clone(&interface.drained),
        Arc::clone(&interface.resumed),
    );
    let ripper = Ripper::new(Arc::new(interface), store.clone(), Vec::new(), None).unwrap();
    ripper.start("1", None, 0).unwrap();
    while !drained.load(Ordering::Acquire) {
        std::thread::yield_now();
    }

    ripper.set_monitor(true);
    ripper.note("gap: interrupted");
    ripper.pause().unwrap();
    ripper.stop_playback().unwrap();
    ripper.set_monitor(false);
    ripper.note("resumed");
    resumed.store(true, Ordering::Release);
    while ripper.status().frames < 5 * RATE as u64 {
        std::thread::yield_now();
    }
    ripper.stop().unwrap();

    assert_eq!(store.take.lock().unwrap().len(), 5 * RATE as usize);
    let log = store.log.lock().unwrap();
    let noted = log
        .iter()
        .find_map(|s| s.decision.as_deref().filter(|d| d.contains("gap")));
    assert_eq!(noted, Some("gap: interrupted; resumed"));
}

#[test]
fn a_recording_made_outside_the_ripper_stops_once_its_music_is_followed_by_the_silence_set() {
    let mut stop = SilenceStop::new(RATE, 3);

    let during = [
        stop.push(&stereo_of(&sine(2.0, 220.0, 0.3))),
        stop.push(&stereo_of(&hum(2.5))),
    ];
    let after = stop.push(&stereo_of(&hum(1.0)));

    assert_eq!(during, [false, false]);
    assert!(after);
}
