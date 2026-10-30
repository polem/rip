//! `Capture` on the system's audio inputs, through cpal.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc;

use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, StreamConfig, SupportedStreamConfigRange};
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

    /// Opens the stream on a thread of its own; dropping the handle closes it.
    fn open(
        &self,
        input: Option<&str>,
        frames: Producer<[f32; 2]>,
        glitches: Arc<Glitches>,
    ) -> Result<Opened> {
        let input = input.map(str::to_string);
        let (stop, stopped) = mpsc::channel::<()>();
        let (started, result) = mpsc::channel();
        // cpal streams are not `Send` on every host: they live and die on this thread.
        let thread =
            std::thread::spawn(
                move || match open_stream(input.as_deref(), frames, glitches) {
                    Ok((stream, rate)) => {
                        let _ = started.send(Ok(rate));
                        let _ = stopped.recv();
                        drop(stream);
                    }
                    Err(e) => {
                        let _ = started.send(Err(e));
                    }
                },
            );
        let rate = result.recv()??;
        Ok(Opened {
            rate,
            stream: Box::new(Stream {
                stop: Some(stop),
                thread: Some(thread),
            }),
        })
    }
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

/// Stereo when there is, at the device's highest rate up to `MAX_RATE`: Android resamples any other.
fn input_config(ranges: impl Iterator<Item = SupportedStreamConfigRange>) -> Result<StreamConfig> {
    let rate =
        |r: &SupportedStreamConfigRange| r.max_sample_rate().min(MAX_RATE).max(r.min_sample_rate());
    let range = ranges
        // AAudio converts floats for any device, even one that lists 16-bit only.
        .filter(|r| r.sample_format() == SampleFormat::F32 || cfg!(target_os = "android"))
        .max_by_key(|r| (r.channels().min(2), rate(r)))
        .context("no f32 input config")?;
    let rate = rate(&range);
    Ok(range.with_sample_rate(rate).config())
}

fn open_stream(
    input: Option<&str>,
    mut frames: Producer<[f32; 2]>,
    glitches: Arc<Glitches>,
) -> Result<(cpal::Stream, u32)> {
    let device = find_device(input)?;
    let config = input_config(device.supported_input_configs()?)?;
    let (channels, rate) = (usize::from(config.channels), config.sample_rate);
    let errors = Arc::clone(&glitches);
    let stream = device.build_input_stream(
        config,
        move |data: &[f32], _: &_| {
            let count = data.len() / channels;
            let room = count.min(frames.slots());
            let chunk = frames.write_chunk_uninit(room).unwrap();
            if channels == 1 {
                chunk.fill_from_iter(data.iter().map(|&s| [s; 2]));
            } else {
                chunk.fill_from_iter(data.chunks_exact(channels).map(|f| [f[0], f[1]]));
            }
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
