use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use rip_core::ports::{Capture, Glitches, Input, Opened, Playback, Store, TakeWriter};
use rip_core::{Album, Colour, Export, Level, Ripper, Second, Side, SnapMode, Sound, Track};
use rtrb::{Consumer, Producer};

const RATE: u32 = 1000;

const NORMALISED: Sound = Sound {
    declick: false,
    declick_sensitivity: 0.5,
    decrackle: false,
    decrackle_sensitivity: 0.0,
    rumble: false,
    rumble_hz: 20.0,
    mono_bass: false,
    mono_bass_hz: 100.0,
    normalise: true,
    colour: Colour::Neutral,
    intensity: 0.0,
    deess: false,
    deess_intensity: 0.0,
};

struct NoCapture;

impl Capture for NoCapture {
    fn inputs(&self) -> Result<Vec<Input>> {
        unreachable!()
    }

    fn open(
        &self,
        _: Option<&str>,
        _: usize,
        _: Option<u32>,
        _: Producer<[f32; 2]>,
        _: Arc<AtomicBool>,
        _: Arc<Glitches>,
    ) -> Result<Opened> {
        unreachable!()
    }
}

/// One album whose side A plays `take`, its other sides without a take.
struct Memory {
    album: Mutex<Album>,
    take: Vec<[f32; 2]>,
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
        unreachable!()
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
        file: &str,
        start: u64,
        frames: u64,
        chunk: &mut dyn FnMut(&[[f32; 2]]),
    ) -> Result<()> {
        if file != "side-a.wav" {
            return Err(io::Error::from(io::ErrorKind::NotFound).into());
        }
        chunk(&self.take[start as usize..(start + frames) as usize]);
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

    fn save_log(&self, _: &str, _: &str, _: &[Second]) -> Result<()> {
        unreachable!()
    }

    fn collection(&self) -> Result<Vec<rip_core::Candidate>> {
        unreachable!()
    }

    fn save_collection(&self, _: &[rip_core::Candidate]) -> Result<()> {
        unreachable!()
    }
}

/// An output at `rate` whatever it is asked, pulling frames as fast as they come: it keeps what it heard.
struct Speaker {
    rate: Option<u32>,
    heard: Arc<Mutex<Vec<[f32; 2]>>>,
}

impl Playback for Speaker {
    fn open(
        &self,
        rate: u32,
        mut frames: Consumer<[f32; 2]>,
        played: Arc<AtomicU64>,
    ) -> Result<Opened> {
        let heard = Arc::clone(&self.heard);
        std::thread::spawn(move || {
            while !frames.is_abandoned() || !frames.is_empty() {
                let chunk = frames.read_chunk(frames.slots()).unwrap();
                let (first, second) = chunk.as_slices();
                heard.lock().unwrap().extend(first.iter().chain(second));
                played.fetch_add(chunk.len() as u64, Ordering::Relaxed);
                chunk.commit_all();
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        Ok(Opened {
            rate: self.rate.unwrap_or(rate),
            stream: Box::new(()),
        })
    }
}

fn ripper(
    album: Album,
    take: Vec<[f32; 2]>,
    output_rate: Option<u32>,
) -> (Ripper, Arc<Mutex<Vec<[f32; 2]>>>) {
    let heard = Arc::default();
    let store = Memory {
        album: Mutex::new(album),
        take,
    };
    let speaker = Speaker {
        rate: output_rate,
        heard: Arc::clone(&heard),
    };
    let ripper = Ripper::new(Arc::new(NoCapture), Arc::new(store), Vec::new(), None)
        .unwrap()
        .with_playback(Arc::new(speaker));
    (ripper, heard)
}

fn album(tracks: Vec<Track>) -> Album {
    Album {
        id: "1".to_string(),
        sides: vec![Side {
            file: "side-a.wav".to_string(),
            rate: RATE,
            frames: 1000,
            tracks,
            speed: None,
            music: Vec::new(),
        }],
        ..Album::default()
    }
}

fn play_to_the_end(ripper: &Ripper, from: u64, processed: bool) {
    ripper.play("1", 0, from, processed, false).unwrap();
    while ripper.position().unwrap().playing {
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn raw_playback_plays_the_take_from_the_frame_asked_to_its_end() {
    let take: Vec<[f32; 2]> = (0..1000).map(|i| [i as f32 / 1000.0; 2]).collect();
    let (ripper, heard) = ripper(album(Vec::new()), take.clone(), None);

    play_to_the_end(&ripper, 400, false);

    assert_eq!(*heard.lock().unwrap(), take[400..]);
    assert_eq!(ripper.position().unwrap().frame, 1000);
}

#[test]
fn processed_playback_normalises_each_track_by_its_own_sound() {
    let tracks = vec![
        Track {
            start: 0,
            end: 500,
            ..Track::default()
        },
        Track {
            start: 500,
            end: 1000,
            sound: Some(Sound {
                normalise: false,
                ..NORMALISED
            }),
            ..Track::default()
        },
    ];
    let mut album = album(tracks);
    album.sound = NORMALISED;
    let (ripper, heard) = ripper(album, vec![[0.25; 2]; 1000], None);
    ripper.measure_gain("1").unwrap();

    play_to_the_end(&ripper, 250, true);

    let heard = heard.lock().unwrap();
    assert_eq!(heard.len(), 750);
    assert!((heard[0][0] - 10f32.powf(-1.0 / 20.0)).abs() < 1e-6);
    assert_eq!(heard[300], [0.25; 2]);
}

#[test]
fn a_side_without_a_take_leaves_the_others_normalised() {
    let mut album = album(vec![Track {
        start: 0,
        end: 1000,
        ..Track::default()
    }]);
    album.sides.push(Side {
        file: "side-b.flac".to_string(),
        ..album.sides[0].clone()
    });
    album.sound = NORMALISED;
    let (ripper, heard) = ripper(album, vec![[0.25; 2]; 1000], None);
    ripper.measure_gain("1").unwrap();

    play_to_the_end(&ripper, 0, true);

    assert!((heard.lock().unwrap()[0][0] - 10f32.powf(-1.0 / 20.0)).abs() < 1e-6);
}

#[test]
fn a_take_the_output_cannot_play_at_its_rate_is_converted_and_its_playhead_kept_in_take_frames() {
    let (ripper, heard) = ripper(album(Vec::new()), vec![[0.5; 2]; 1000], Some(2 * RATE));

    play_to_the_end(&ripper, 0, false);

    assert!(heard.lock().unwrap().len().abs_diff(2000) <= 2);
    assert_eq!(ripper.position().unwrap().frame, 1000);
}

#[test]
fn a_track_keeps_its_own_sound_until_it_is_cleared() {
    let (ripper, _) = ripper(album(vec![Track::default()]), Vec::new(), None);
    let warm = Sound {
        colour: Colour::Warm,
        ..Sound::default()
    };

    let set = ripper.set_sound("1", Some((0, 0)), Some(warm)).unwrap();
    let cleared = ripper.set_sound("1", Some((0, 0)), None).unwrap();

    assert_eq!(set.sides[0].tracks[0].sound, Some(warm));
    assert_eq!(cleared.sides[0].tracks[0].sound, None);
}

#[test]
fn a_handle_dropped_without_snapping_stays_where_it_was_dropped() {
    let (ripper, _) = ripper(album(vec![Track::default()]), Vec::new(), None);

    assert_eq!(ripper.snap("1", 0, 437, SnapMode::Off).unwrap(), 437);
}

fn track_wav(ripper: &Ripper, offset: u64) -> Vec<u8> {
    let mut wav = ripper.track_wav("1", 0, 0, offset).unwrap();
    let mut bytes = Vec::new();
    loop {
        let read = wav.read().unwrap();
        if read.is_empty() {
            return bytes;
        }
        bytes.extend(read);
    }
}

#[test]
fn a_track_streams_as_a_16_bit_wav_through_its_sound() {
    let mut album = album(vec![Track {
        start: 200,
        end: 700,
        ..Track::default()
    }]);
    album.sound = NORMALISED;
    let (ripper, _) = ripper(album, vec![[0.25; 2]; 1000], None);
    ripper.measure_gain("1").unwrap();

    let wav = track_wav(&ripper, 0);

    let normalised = ((10f32.powf(-1.0 / 20.0) * 32767.0).round() as i16).to_le_bytes();
    assert_eq!(wav.len(), 44 + 500 * 4);
    assert_eq!(&wav[..4], b"RIFF");
    assert_eq!(wav[24..28], RATE.to_le_bytes());
    assert_eq!(wav[40..44], 2000u32.to_le_bytes());
    assert_eq!(wav[44..46], normalised);
    assert_eq!(wav[wav.len() - 2..], normalised);
}

#[test]
fn a_track_read_from_any_byte_is_the_rest_of_its_file() {
    let mut album = album(vec![Track {
        start: 200,
        end: 700,
        ..Track::default()
    }]);
    album.sound = Sound::default();
    let take = (0..1000)
        .map(|i| [(i as f32 / 37.0).sin() / 2.0; 2])
        .collect();
    let (ripper, _) = ripper(album, take, None);
    ripper.measure_gain("1").unwrap();

    let whole = track_wav(&ripper, 0);

    assert_eq!(track_wav(&ripper, 1001), whole[1001..]);
}
