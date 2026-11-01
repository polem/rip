use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use rip_core::ports::{Capture, Glitches, Input, Opened, Store};
use rip_core::{Field, Ripper, StopReason};
use rtrb::Producer;
use store_files::Files;

const RATE: u32 = 8000;

/// Plays a record of two songs, two seconds apart, as fast as it is taken.
struct Turntable;

impl Capture for Turntable {
    fn inputs(&self) -> Result<Vec<Input>> {
        Ok(Vec::new())
    }

    fn open(
        &self,
        _: Option<&str>,
        _: usize,
        _: Option<u32>,
        mut frames: Producer<[f32; 2]>,
        _: Arc<AtomicBool>,
        glitches: Arc<Glitches>,
    ) -> Result<Opened> {
        let groove = |i: usize| if i.is_multiple_of(2) { 0.001 } else { -0.001 };
        let song = |i: usize| 0.5 * (i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin();
        let stretches: [(u32, bool); 5] =
            [(1, false), (35, true), (2, false), (40, true), (1, false)];
        let pusher = std::thread::spawn(move || {
            for (seconds, playing) in stretches {
                for i in 0..(seconds * RATE) as usize {
                    let sample = if playing { song(i) } else { groove(i) };
                    while frames.push([sample, sample]).is_err() {
                        std::thread::yield_now();
                    }
                }
            }
            assert_eq!(glitches.dropped.load(Ordering::Relaxed), 0);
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

#[test]
fn a_recorded_side_is_split_at_its_gap_and_exported_as_tagged_24_bit_flac() {
    let library = tempfile::tempdir().unwrap();
    let music = tempfile::tempdir().unwrap();
    let ripper = Ripper::new(
        Arc::new(Turntable),
        Arc::new(Files::new(library.path(), music.path())),
        Vec::new(),
        None,
    )
    .unwrap();
    let id = ripper.create_album().unwrap().id;
    for (field, value) in [
        (Field::Artist, "Artist"),
        (Field::Title, "Record"),
        (Field::Year, "1977"),
    ] {
        ripper.set_field(&id, field, value.into()).unwrap();
    }

    ripper.start(&id, None, 0).unwrap();
    while ripper.status().frames < 79 * 8000 {
        std::thread::yield_now();
    }
    ripper.stop().unwrap();
    let album = ripper.set_track_title(&id, 0, 1, "Second".into()).unwrap();
    let exported = ripper.export(&id).unwrap();

    assert_eq!(album.sides[0].frames, 79 * 8000);
    let names: Vec<_> = exported.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["A1 - Track 1.flac", "A2 - Second.flac"]);
    assert_eq!(exported[1].folder, "Artist/Record (1977)");
    let tag = metaflac::Tag::read_from_path(
        music
            .path()
            .join(&exported[1].folder)
            .join(&exported[1].name),
    )
    .unwrap();
    let info = tag.get_streaminfo().unwrap();
    assert_eq!((info.bits_per_sample, info.sample_rate), (24, 8000));
    assert_eq!(info.min_block_size, info.max_block_size);
    let track = &album.sides[0].tracks[1];
    assert_eq!(info.total_samples, track.end - track.start);
    assert_eq!(
        tag.get_vorbis("TITLE").unwrap().collect::<Vec<_>>(),
        ["Second"]
    );
    assert_eq!(
        tag.get_vorbis("TRACKNUMBER").unwrap().collect::<Vec<_>>(),
        ["2"]
    );
    assert_eq!(
        tag.get_vorbis("DATE").unwrap().collect::<Vec<_>>(),
        ["1977"]
    );
}

#[test]
fn a_side_left_by_a_killed_app_is_found_again() {
    let library = tempfile::tempdir().unwrap();
    let music = tempfile::tempdir().unwrap();
    let killed = Ripper::new(
        Arc::new(Turntable),
        Arc::new(Files::new(library.path(), music.path())),
        Vec::new(),
        None,
    )
    .unwrap();
    let album = killed.create_album().unwrap();
    killed.start(&album.id, None, 0).unwrap();
    while killed.status().frames < 79 * 8000 {
        std::thread::yield_now();
    }
    // Past the take's next flush.
    std::thread::sleep(std::time::Duration::from_millis(1500));
    std::mem::forget(killed);

    let ripper = Ripper::new(
        Arc::new(Turntable),
        Arc::new(Files::new(library.path(), music.path())),
        Vec::new(),
        None,
    )
    .unwrap();
    let albums = ripper.albums().unwrap();

    let side = &albums[0].sides[0];
    // Up to the last whole FLAC block.
    assert_eq!(side.frames, 79 * 8000 / 4096 * 4096);
    assert_eq!(side.tracks.len(), 2);
}

#[test]
fn an_imported_file_becomes_a_side_split_at_its_gap_and_analysed() {
    let library = tempfile::tempdir().unwrap();
    let music = tempfile::tempdir().unwrap();
    let store = Arc::new(Files::new(library.path(), music.path()));
    let ripper = Ripper::new(Arc::new(Turntable), store.clone(), Vec::new(), None).unwrap();
    let id = ripper.create_album().unwrap().id;
    let wav = library.path().join("side.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&wav, spec).unwrap();
    for (seconds, playing) in [(1, false), (35, true), (2, false), (40, true), (1, false)] {
        for i in 0..seconds * RATE {
            let song = (i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin() * 16_000.0;
            let groove = if i % 2 == 0 { 30 } else { -30 };
            writer
                .write_sample(if playing { song as i16 } else { groove })
                .unwrap();
        }
    }
    writer.finalize().unwrap();

    let audio = store_files::open_audio(&wav).unwrap();
    assert_eq!(
        (audio.rate, audio.frames, audio.lossy),
        (RATE, Some(79 * 8000), false)
    );
    ripper.import_side(&id, audio).unwrap();
    while ripper.status().recording {
        std::thread::yield_now();
    }
    assert_eq!(ripper.status().stop_reason, Some(StopReason::EndOfFile));
    let album = ripper.stop().unwrap();

    let side = &album.sides[0];
    assert_eq!((side.frames, side.tracks.len()), (79 * 8000, 2));
    assert_eq!(store.levels(&id, &side.file).unwrap().len(), 79 * 20);
    assert!(side.tracks.iter().all(|t| t.tuning_cents.is_some()));
}
