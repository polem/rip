use std::f32::consts::TAU;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};

use anyhow::Result;
use rip_core::ports::{Capture, Glitches, Input, Opened, Processed, Store, TakeWriter};
use rip_core::sound::Processor;
use rip_core::{Album, Colour, Export, ExportState, Level, Ripper, Second, Side, Sound, Track};
use rtrb::Producer;

const RATE: u32 = 48_000;

/// Nothing of the chain but, when `normalise`, its gain.
fn chain(normalise: bool) -> Sound {
    Sound {
        declick: false,
        decrackle: false,
        rumble: false,
        normalise,
        colour: Colour::Neutral,
        intensity: 0.0,
        deess: false,
        mono_bass: false,
        ..Sound::default()
    }
}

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

/// One album of one side playing `take`, under any id, as last saved: it keeps what it is asked to export. Album "1" encodes
/// only while `gate` is open.
struct Memory {
    album: Mutex<Album>,
    take: Vec<[f32; 2]>,
    exported: Mutex<Vec<Export>>,
    gate: RwLock<()>,
}

impl Store for Memory {
    fn albums(&self) -> Result<Vec<Album>> {
        Ok(vec![self.album.lock().unwrap().clone()])
    }

    fn album(&self, id: &str) -> Result<Album> {
        Ok(Album {
            id: id.to_string(),
            ..self.album.lock().unwrap().clone()
        })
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
        _: &str,
        start: u64,
        frames: u64,
        chunk: &mut dyn FnMut(&[[f32; 2]]),
    ) -> Result<()> {
        chunk(&self.take[start as usize..(start + frames) as usize]);
        Ok(())
    }

    fn remove_take(&self, _: &str, _: &str) -> Result<()> {
        unreachable!()
    }

    fn process<'a>(
        &'a self,
        album: &str,
        export: &Export,
        measure: &mut dyn FnMut(&[[f32; 2]]),
    ) -> Result<Box<dyn Processed + 'a>> {
        let mut processor = Processor::new(RATE, &export.sound);
        let mut out = Vec::new();
        processor.process(
            &self.take[export.start as usize..export.end as usize],
            &mut out,
        );
        processor.finish(&mut out);
        measure(&out);
        Ok(Box::new(Kept {
            exported: &self.exported,
            gate: (album == "1").then_some(&self.gate),
        }))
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

struct Kept<'a> {
    exported: &'a Mutex<Vec<Export>>,
    gate: Option<&'a RwLock<()>>,
}

impl Processed for Kept<'_> {
    fn export(self: Box<Self>, export: &Export, progress: &mut dyn FnMut(f32)) -> Result<()> {
        let _open = self.gate.map(|gate| gate.read().unwrap());
        progress(1.0);
        self.exported.lock().unwrap().push(export.clone());
        Ok(())
    }
}

/// Five seconds of a 997 Hz sine at `amplitude` on both channels.
fn sine(amplitude: f32) -> Vec<[f32; 2]> {
    (0..5 * RATE)
        .map(|i| [amplitude * (i as f32 * 997.0 * TAU / RATE as f32).sin(); 2])
        .collect()
}

/// A side of two five-second tracks, `first` then `second`, through `sound`.
fn ripper(first: Vec<[f32; 2]>, second: Vec<[f32; 2]>, sound: Sound) -> (Ripper, Arc<Memory>) {
    let track = |start| Track {
        start,
        end: start + u64::from(5 * RATE),
        ..Track::default()
    };
    let album = Album {
        id: "1".to_string(),
        sides: vec![Side {
            file: "side-a.wav".to_string(),
            rate: RATE,
            frames: u64::from(10 * RATE),
            tracks: vec![track(0), track(u64::from(5 * RATE))],
            speed: None,
            music: Vec::new(),
        }],
        sound,
        ..Album::default()
    };
    let store = Arc::new(Memory {
        album: Mutex::new(album),
        take: [first, second].concat(),
        exported: Mutex::default(),
        gate: RwLock::default(),
    });
    let ripper = Ripper::new(Arc::new(NoCapture), store.clone(), Vec::new(), None).unwrap();
    (ripper, store)
}

/// What each export of `ripper`'s side was asked.
fn export(first: Vec<[f32; 2]>, second: Vec<[f32; 2]>, sound: Sound) -> Vec<Export> {
    let (ripper, store) = ripper(first, second, sound);

    ripper.export("1").unwrap();

    let mut exported = store.exported.lock().unwrap().clone();
    exported.sort_by_key(|e| e.start);
    exported
}

fn tag<'a>(export: &'a Export, key: &str) -> &'a str {
    let (_, value) = export.tags.iter().find(|(k, _)| k == key).unwrap();
    value
}

/// A `REPLAYGAIN_*_GAIN` tag's dB.
fn db(export: &Export, key: &str) -> f32 {
    tag(export, key)
        .strip_suffix(" dB")
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
fn album_gain_is_the_same_for_every_track_and_puts_the_loudest_track_s_peak_at_minus_1_dbfs() {
    let exported = export(sine(0.125), sine(0.5), chain(true));

    assert_eq!(exported[0].gain, exported[1].gain);
    assert!((0.5 * exported[1].gain - 10f32.powf(-1.0 / 20.0)).abs() < 1e-4);
}

#[test]
fn quiet_tracks_keep_their_relative_level() {
    let exported = export(sine(0.125), sine(0.5), chain(true));

    assert_eq!(tag(&exported[0], "REPLAYGAIN_TRACK_PEAK"), "0.222813");
    assert_eq!(tag(&exported[1], "REPLAYGAIN_TRACK_PEAK"), "0.891251");
    assert_eq!(tag(&exported[0], "REPLAYGAIN_ALBUM_PEAK"), "0.891251");
}

#[test]
fn replaygain_brings_a_minus_18_lufs_sine_to_0_db_a_louder_one_down_by_its_excess_and_the_album_by_its_pooled_loudness()
 {
    let exported = export(sine(10f32.powf(-18.0 / 20.0)), sine(0.5), chain(false));

    assert!(db(&exported[0], "REPLAYGAIN_TRACK_GAIN").abs() < 0.05);
    assert!((db(&exported[1], "REPLAYGAIN_TRACK_GAIN") + 11.98).abs() < 0.05);
    assert!((db(&exported[0], "REPLAYGAIN_ALBUM_GAIN") + 9.23).abs() < 0.05);
    assert_eq!(tag(&exported[1], "REPLAYGAIN_TRACK_PEAK"), "0.500000");
}

#[test]
fn an_export_s_progress_ends_with_every_track_done_and_no_time_left() {
    let (ripper, _) = ripper(sine(0.125), sine(0.5), chain(true));
    assert_eq!(ripper.export_progress("1"), None);

    ripper.export("1").unwrap();

    let progress = ripper.export_progress("1").unwrap();
    assert_eq!(progress.tracks, [1.0, 1.0]);
    assert_eq!(progress.seconds_left, Some(0.0));
}

#[test]
fn another_album_exports_while_one_is_exporting_but_the_same_album_is_refused() {
    let (ripper, store) = ripper(sine(0.125), sine(0.5), chain(true));
    let closed = store.gate.write().unwrap();
    std::thread::scope(|scope| {
        let first = scope.spawn(|| ripper.export("1"));
        // Processed, its tracks wait at the gate to be encoded.
        while ripper
            .export_progress("1")
            .is_none_or(|p| p.tracks != [0.8, 0.8])
        {
            std::thread::yield_now();
        }

        ripper.export("2").unwrap();
        let refused = ripper.export("1").unwrap_err();

        assert_eq!(ripper.export_progress("2").unwrap().tracks, [1.0, 1.0]);
        assert_eq!(ripper.export_progress("1").unwrap().tracks, [0.8, 0.8]);
        assert_eq!(refused.to_string(), "the record is already being exported");
        drop(closed);
        first.join().unwrap().unwrap();
        assert_eq!(ripper.export_progress("1").unwrap().tracks, [1.0, 1.0]);
    });
}

#[test]
fn an_export_leaves_the_album_exported_and_current() {
    let (ripper, store) = ripper(sine(0.125), sine(0.5), chain(true));

    ripper.export("1").unwrap();

    let state = store.album("1").unwrap().export_state();
    assert!(matches!(state, ExportState::Current { .. }));
}

#[test]
fn retitling_an_exported_album_outdates_its_export() {
    let (ripper, store) = ripper(sine(0.125), sine(0.5), chain(true));
    ripper.export("1").unwrap();
    let mut album = store.album("1").unwrap();

    album.title = "Another title".to_string();

    assert!(matches!(album.export_state(), ExportState::Outdated { .. }));
}

#[test]
fn photographing_an_exported_album_s_run_out_keeps_its_export_current() {
    let (ripper, store) = ripper(sine(0.125), sine(0.5), chain(true));
    ripper.export("1").unwrap();
    let mut album = store.album("1").unwrap();

    album.runout.push("STRICTLY 1 A".to_string());

    assert!(matches!(album.export_state(), ExportState::Current { .. }));
}
