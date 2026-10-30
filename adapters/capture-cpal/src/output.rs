use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};
use rip_core::ports::{Opened, Playback};
use rtrb::Consumer;

use crate::{Cpal, on_own_thread};

impl Playback for Cpal {
    fn open(
        &self,
        rate: u32,
        frames: Consumer<[f32; 2]>,
        played: Arc<AtomicU64>,
    ) -> Result<Opened> {
        on_own_thread(move || open_stream(rate, frames, played), |_| {})
    }
}

/// Stereo when there is, at `rate` when the device plays it, else at its default.
pub(crate) fn output_config(device: &cpal::Device, rate: u32) -> Result<StreamConfig> {
    let at_rate = (device.supported_output_configs()?)
        // AAudio converts floats for any device, as it does for inputs.
        .filter(|r| r.sample_format() == SampleFormat::F32 || cfg!(target_os = "android"))
        .filter(|r| (r.min_sample_rate()..=r.max_sample_rate()).contains(&rate))
        .max_by_key(|r| r.channels().min(2));
    Ok(match at_rate {
        Some(range) => range.with_sample_rate(rate).config(),
        None => device.default_output_config()?.config(),
    })
}

fn open_stream(
    rate: u32,
    mut frames: Consumer<[f32; 2]>,
    played: Arc<AtomicU64>,
) -> Result<(cpal::Stream, u32)> {
    let device = (cpal::default_host().default_output_device()).context("no audio output")?;
    let config = output_config(&device, rate)?;
    let (channels, rate) = (usize::from(config.channels), config.sample_rate);
    let stream = device.build_output_stream(
        config,
        move |data: &mut [f32], _: &_| {
            let count = (data.len() / channels).min(frames.slots());
            let chunk = frames.read_chunk(count).unwrap();
            let (first, second) = chunk.as_slices();
            let mut out = data.chunks_exact_mut(channels);
            for (out, &frame) in out.by_ref().zip(first.iter().chain(second)) {
                put(out, frame);
            }
            chunk.commit_all();
            out.flatten().for_each(|s| *s = 0.0);
            played.fetch_add(count as u64, Ordering::Relaxed);
        },
        // A glitch on the output is only heard: the take is untouched.
        |_| {},
        None,
    )?;
    stream.play()?;
    Ok((stream, rate))
}

/// A stereo frame into an output frame of any channels.
pub(crate) fn put(out: &mut [f32], [left, right]: [f32; 2]) {
    match out {
        [mono] => *mono = (left + right) / 2.0,
        [l, r, rest @ ..] => {
            (*l, *r) = (left, right);
            rest.fill(0.0);
        }
        [] => {}
    }
}
