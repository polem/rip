use std::sync::{Arc, Mutex};

use anyhow::Result;
use rip_core::inputs::stereo;
use rip_core::ports::{Capture, Glitches, Input, Opened, Store, TakeWriter};
use rip_core::{Album, Export, Level, Ripper, Status};
use rtrb::Producer;

const RATE: u32 = 1000;

/// A six-channel interface whose every frame is `frames`' next, once.
struct Interface {
    frames: Vec<[f32; 6]>,
}

impl Capture for Interface {
    fn inputs(&self) -> Result<Vec<Input>> {
        unreachable!()
    }

    fn open(
        &self,
        _: Option<&str>,
        pair: usize,
        mut producer: Producer<[f32; 2]>,
        _: Arc<Glitches>,
    ) -> Result<Opened> {
        let frames = self.frames.clone();
        let pusher = std::thread::spawn(move || {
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

    fn read(&self, _: &str, _: &str, _: u64, _: u64, _: &mut dyn FnMut(&[[f32; 2]])) -> Result<()> {
        unreachable!()
    }

    fn remove_take(&self, _: &str, _: &str) -> Result<()> {
        unreachable!()
    }

    fn export(&self, _: &str, _: &Export) -> Result<()> {
        unreachable!()
    }

    fn save_cover(&self, _: &str, _: &[u8]) -> Result<String> {
        unreachable!()
    }
}

/// Records `frames` from the pair `pair`: the status once they are all written, and the take.
fn record(frames: Vec<[f32; 6]>, pair: usize) -> (Status, Vec<[f32; 2]>) {
    let count = frames.len() as u64;
    let store = Arc::new(Memory::default());
    let ripper = Ripper::new(
        Arc::new(Interface { frames }),
        store.clone(),
        Vec::new(),
        None,
    )
    .unwrap();
    ripper.start("1", None, pair).unwrap();
    let status = loop {
        let status = ripper.status();
        if status.frames == count {
            break status;
        }
        std::thread::yield_now();
    };
    ripper.stop().unwrap();
    let take = store.take.lock().unwrap().clone();
    (status, take)
}

#[test]
fn a_recording_takes_the_channels_of_its_pair() {
    let (_, take) = record(vec![[0.0, 0.1, 0.2, 0.3, 0.4, 0.5]; 100], 2);

    assert_eq!(take, vec![[0.4, 0.5]; 100]);
}

#[test]
fn ten_seconds_below_minus_40_dbfs_are_reported_quiet() {
    let (status, _) = record(vec![[0.009; 6]; 10 * RATE as usize], 0);

    assert!(status.quiet);
}

#[test]
fn a_peak_above_minus_40_dbfs_in_the_last_ten_seconds_is_not_quiet() {
    let mut frames = vec![[0.009; 6]; 10 * RATE as usize];
    frames[500] = [0.5; 6];

    let (status, _) = record(frames, 0);

    assert!(!status.quiet);
}
