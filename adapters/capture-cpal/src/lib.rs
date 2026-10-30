//! `Capture` on the system's audio inputs and `Playback` on its output, through cpal.

mod monitor;
mod output;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, StreamConfig, SupportedStreamConfigRange};
use rip_core::inputs::stereo;
use rip_core::ports::{Capture, Glitches, Input, Opened};
use rtrb::Producer;

use crate::monitor::Monitor;

/// Higher rates only make larger files of a record.
const MAX_RATE: u32 = 96_000;
/// How soon a stream's thread acts on a change, such as listening to the input.
const TICK: Duration = Duration::from_millis(50);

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
        monitor: Arc<AtomicBool>,
        glitches: Arc<Glitches>,
    ) -> Result<Opened> {
        let input = input.map(str::to_string);
        on_own_thread(
            move || open_stream(input.as_deref(), pair, frames, monitor, glitches),
            |(_, monitor): &mut (cpal::Stream, Monitor)| monitor.tick(),
        )
    }
}

/// Opens streams on a thread of its own, which `tick`s them now and then; dropping the handle closes them.
fn on_own_thread<T: 'static>(
    open: impl FnOnce() -> Result<(T, u32)> + Send + 'static,
    mut tick: impl FnMut(&mut T) + Send + 'static,
) -> Result<Opened> {
    let (stop, stopped) = mpsc::channel::<()>();
    let (started, result) = mpsc::channel();
    // cpal streams are not `Send` on every host: they live and die on this thread.
    let thread = std::thread::spawn(move || match open() {
        Ok((mut streams, rate)) => {
            let _ = started.send(Ok(rate));
            while stopped.recv_timeout(TICK) == Err(RecvTimeoutError::Timeout) {
                tick(&mut streams);
            }
            drop(streams);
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
    on: Arc<AtomicBool>,
    glitches: Arc<Glitches>,
) -> Result<((cpal::Stream, Monitor), u32)> {
    let device = find_device(input)?;
    let config = input_config(device.supported_input_configs()?, pair)?;
    let (channels, rate) = (usize::from(config.channels), config.sample_rate);
    let (mut listened, heard) = monitor::ring(rate);
    let monitor = Monitor {
        on: Arc::clone(&on),
        rate,
        frames: Some(heard),
        stream: None,
    };
    let errors = Arc::clone(&glitches);
    let stream = device.build_input_stream(
        config,
        move |data: &[f32], _: &_| {
            let monitor = on.load(Ordering::Relaxed).then_some(&mut listened);
            route(data, channels, pair, &mut frames, monitor, &glitches);
        },
        move |_| {
            errors.errors.fetch_add(1, Ordering::Relaxed);
        },
        None,
    )?;
    stream.play()?;
    Ok(((stream, monitor), rate))
}

/// Pushes the frames of `data`, `channels` samples each, to the take's `frames`, and to `monitor` when listened to:
/// frames the take has no room for are lost, and counted; those the monitor has none for are only not heard.
fn route(
    data: &[f32],
    channels: usize,
    pair: usize,
    frames: &mut Producer<[f32; 2]>,
    monitor: Option<&mut Producer<[f32; 2]>>,
    glitches: &Glitches,
) {
    let count = data.len() / channels;
    let push = |ring: &mut Producer<[f32; 2]>| {
        let room = count.min(ring.slots());
        let chunk = ring.write_chunk_uninit(room).unwrap();
        chunk.fill_from_iter(data.chunks_exact(channels).map(|f| stereo(f, pair)))
    };
    let room = push(frames);
    if room < count {
        (glitches.dropped).fetch_add((count - room) as u64, Ordering::Relaxed);
    }
    if let Some(monitor) = monitor {
        push(monitor);
    }
}

#[cfg(test)]
mod tests {
    use rtrb::{Consumer, RingBuffer};

    use super::*;

    /// Two frames of a four-channel input.
    const DATA: [f32; 8] = [0.0, 0.1, 0.2, 0.3, 1.0, 1.1, 1.2, 1.3];

    fn drain(consumer: &mut Consumer<[f32; 2]>) -> Vec<[f32; 2]> {
        std::iter::from_fn(|| consumer.pop().ok()).collect()
    }

    #[test]
    fn a_listened_input_reaches_both_the_take_and_the_output() {
        let (mut take, mut taken) = RingBuffer::new(4);
        let (mut monitor, mut heard) = RingBuffer::new(4);

        route(
            &DATA,
            4,
            1,
            &mut take,
            Some(&mut monitor),
            &Glitches::default(),
        );

        assert_eq!(drain(&mut taken), [[0.2, 0.3], [1.2, 1.3]]);
        assert_eq!(drain(&mut heard), [[0.2, 0.3], [1.2, 1.3]]);
    }

    #[test]
    fn frames_the_output_has_no_room_for_are_not_lost_from_the_take() {
        let (mut take, mut taken) = RingBuffer::new(4);
        let (mut monitor, mut heard) = RingBuffer::new(1);
        let glitches = Glitches::default();

        route(&DATA, 4, 1, &mut take, Some(&mut monitor), &glitches);

        assert_eq!(drain(&mut taken), [[0.2, 0.3], [1.2, 1.3]]);
        assert_eq!(drain(&mut heard), [[0.2, 0.3]]);
        assert_eq!(glitches.dropped.load(Ordering::Relaxed), 0);
    }
}
