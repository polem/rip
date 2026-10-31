//! `Capture` on the system's audio inputs and `Playback` on its output, through cpal.

mod monitor;
mod output;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    Device, ErrorKind, InterfaceType, SampleFormat, StreamConfig, SupportedStreamConfigRange,
};
use rip_core::inputs::{sample_rate, stereo};
use rip_core::ports::{Capture, Glitches, Input, Opened};
use rtrb::Producer;

use crate::monitor::Monitor;

/// How soon a stream's thread acts on a change, such as listening to the input.
const TICK: Duration = Duration::from_millis(50);

pub struct Cpal;

impl Capture for Cpal {
    fn inputs(&self) -> Result<Vec<Input>> {
        Ok(cpal::default_host()
            .input_devices()?
            .filter_map(|device| {
                let description = device.description().ok()?;
                // Bluetooth microphones take calls, at 16 kHz or less: Android lists them among its inputs.
                if description.interface_type() == InterfaceType::Bluetooth {
                    return None;
                }
                Some(Input {
                    id: device.id().ok()?.to_string(),
                    name: description.name().to_string(),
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
        rate: Option<u32>,
        frames: Producer<[f32; 2]>,
        monitor: Arc<AtomicBool>,
        glitches: Arc<Glitches>,
    ) -> Result<Opened> {
        let input = input.map(str::to_string);
        on_own_thread(
            move || open_stream(input.as_deref(), pair, rate, frames, monitor, glitches),
            |(stream, monitor): &mut (cpal::Stream, Monitor)| {
                // cpal resumes after an interruption only when the system says it should: a take resumes whenever
                // the session is active again. Playing a playing stream does nothing.
                #[cfg(target_os = "ios")]
                let _ = stream.play();
                #[cfg(not(target_os = "ios"))]
                let _ = stream;
                monitor.tick()
            },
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

/// The fewest channels holding the pair `pair`, or its first channel when it is the last and incomplete, at `rate` or
/// as `sample_rate` picks one.
fn input_config(
    ranges: impl Iterator<Item = SupportedStreamConfigRange>,
    pair: usize,
    rate: Option<u32>,
) -> Result<StreamConfig> {
    let needed = 2 * pair as u16 + 2;
    // AAudio converts floats for any device, even one that lists 16-bit only.
    let ranges: Vec<_> = (ranges)
        .filter(|r| r.sample_format() == SampleFormat::F32 || cfg!(target_os = "android"))
        .collect();
    let channels =
        (ranges.iter().map(|r| r.channels().min(needed)).max()).context("no f32 input config")?;
    ensure!(
        channels >= needed - 1,
        "the input has no channel {}",
        needed - 1
    );
    // Core Audio lists each rate as a range of its own.
    let ranges: Vec<_> = (ranges.into_iter())
        .filter(|r| r.channels().min(needed) == channels)
        .collect();
    let bounds = |r: &SupportedStreamConfigRange| (r.min_sample_rate(), r.max_sample_rate());
    let rate = sample_rate(rate, ranges.iter().map(bounds)).unwrap();
    // Android lists each channel count a USB interface takes, its USB audio validated in stereo only: the fewest asks
    // least of it.
    let range = (ranges.into_iter())
        .filter(|r| (r.min_sample_rate()..=r.max_sample_rate()).contains(&rate))
        .min_by_key(SupportedStreamConfigRange::channels)
        .unwrap();
    Ok(range.with_sample_rate(rate).config())
}

fn open_stream(
    input: Option<&str>,
    pair: usize,
    rate: Option<u32>,
    mut frames: Producer<[f32; 2]>,
    on: Arc<AtomicBool>,
    glitches: Arc<Glitches>,
) -> Result<((cpal::Stream, Monitor), u32)> {
    let device = find_device(input)?;
    let config = input_config(device.supported_input_configs()?, pair, rate)?;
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
        move |error| {
            // A route that changed under the stream, headphones coming or going, leaves it recording.
            match error.kind() {
                ErrorKind::DeviceChanged => {}
                ErrorKind::DeviceNotAvailable => errors.unplugged.store(true, Ordering::Release),
                _ => {
                    errors.errors.fetch_add(1, Ordering::Relaxed);
                }
            }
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
