//! `Capture` on the system's audio inputs and `Playback` on its output, through cpal.

mod output;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc;

use anyhow::{Context, Result, ensure};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, StreamConfig, SupportedStreamConfigRange};
use rip_core::inputs::stereo;
use rip_core::ports::{Capture, Glitches, Input, Opened};
use rtrb::Producer;

/// Higher rates only make larger files of a record.
const MAX_RATE: u32 = 96_000;

pub struct Cpal;

impl Capture for Cpal {
    fn inputs(&self) -> Result<Vec<Input>> {
        Ok(cpal::default_host()
            .input_devices()?
            .filter_map(|device| {
                Some(Input {
                    id: device.id().ok()?.to_string(),
                    name: device.description().ok()?.name().to_string(),
                    channels: device
                        .supported_input_configs()
                        .ok()?
                        .map(|r| r.channels())
                        .max()?,
                })
            })
            .collect())
    }

    fn open(
        &self,
        input: Option<&str>,
        pair: usize,
        frames: Producer<[f32; 2]>,
        glitches: Arc<Glitches>,
    ) -> Result<Opened> {
        let input = input.map(str::to_string);
        on_own_thread(move || open_stream(input.as_deref(), pair, frames, glitches))
    }
}

/// Opens a stream on a thread of its own; dropping the handle closes it.
fn on_own_thread(
    open: impl FnOnce() -> Result<(cpal::Stream, u32)> + Send + 'static,
) -> Result<Opened> {
    let (stop, stopped) = mpsc::channel::<()>();
    let (started, result) = mpsc::channel();
    // cpal streams are not `Send` on every host: they live and die on this thread.
    let thread = std::thread::spawn(move || match open() {
        Ok((stream, rate)) => {
            let _ = started.send(Ok(rate));
            let _ = stopped.recv();
            drop(stream);
        }
        Err(e) => {
            let _ = started.send(Err(e));
        }
    });
    let rate = result.recv()??;
    Ok(Opened {
        rate,
        stream: Box::new(Stream {
            stop: Some(stop),
            thread: Some(thread),
        }),
    })
}

/// Dropping it closes the stream, and returns once it is.
struct Stream {
    stop: Option<mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn find_device(id: Option<&str>) -> Result<Device> {
    let host = cpal::default_host();
    match id {
        Some(id) => host
            .device_by_id(&id.parse()?)
            .with_context(|| format!("no audio input {id}")),
        None => host.default_input_device().context("no audio input"),
    }
}

/// Enough channels for the pair `pair` when there are, at the device's highest rate up to `MAX_RATE`: Android
/// resamples any other.
fn input_config(
    ranges: impl Iterator<Item = SupportedStreamConfigRange>,
    pair: usize,
) -> Result<StreamConfig> {
    let needed = 2 * pair as u16 + 2;
    let rate =
        |r: &SupportedStreamConfigRange| r.max_sample_rate().min(MAX_RATE).max(r.min_sample_rate());
    let range = ranges
        // AAudio converts floats for any device, even one that lists 16-bit only.
        .filter(|r| r.sample_format() == SampleFormat::F32 || cfg!(target_os = "android"))
        // Core Audio lists each rate as a range of its own: those above `MAX_RATE` come last.
        .max_by_key(|r| (r.channels().min(needed), rate(r) <= MAX_RATE, rate(r)))
        .context("no f32 input config")?;
    ensure!(
        range.channels() >= needed || (pair == 0 && range.channels() == 1),
        "the input has no channels {}–{}",
        needed - 1,
        needed
    );
    let rate = rate(&range);
    Ok(range.with_sample_rate(rate).config())
}

fn open_stream(
    input: Option<&str>,
    pair: usize,
    mut frames: Producer<[f32; 2]>,
    glitches: Arc<Glitches>,
) -> Result<(cpal::Stream, u32)> {
    let device = find_device(input)?;
    let config = input_config(device.supported_input_configs()?, pair)?;
    let (channels, rate) = (usize::from(config.channels), config.sample_rate);
    let errors = Arc::clone(&glitches);
    let stream = device.build_input_stream(
        config,
        move |data: &[f32], _: &_| {
            let count = data.len() / channels;
            let room = count.min(frames.slots());
            let chunk = frames.write_chunk_uninit(room).unwrap();
            chunk.fill_from_iter(data.chunks_exact(channels).map(|f| stereo(f, pair)));
            if room < count {
                (glitches.dropped).fetch_add((count - room) as u64, Ordering::Relaxed);
            }
        },
        move |_| {
            errors.errors.fetch_add(1, Ordering::Relaxed);
        },
        None,
    )?;
    stream.play()?;
    Ok((stream, rate))
}
