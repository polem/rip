//! Listening to the input as it is recorded, on the default output.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::output::{output_config, put};

/// Frames between the input and the output: a twentieth of a second, which bounds the delay heard and what the two
/// devices' clocks drift apart by.
pub(crate) fn ring(rate: u32) -> (Producer<[f32; 2]>, Consumer<[f32; 2]>) {
    RingBuffer::new(rate as usize / 20)
}

/// The output the input is listened on: opened once `on` is first set, then kept until the input closes, playing
/// what the input pushes while `on`, silence otherwise.
pub(crate) struct Monitor {
    pub(crate) on: Arc<AtomicBool>,
    pub(crate) rate: u32,
    pub(crate) frames: Option<Consumer<[f32; 2]>>,
    pub(crate) stream: Option<cpal::Stream>,
}

impl Monitor {
    pub(crate) fn tick(&mut self) {
        if self.on.load(Ordering::Relaxed)
            && let Some(frames) = self.frames.take()
        {
            // Failing, it is only not heard: the take is untouched.
            self.stream = open_stream(self.rate, frames).ok();
        }
    }
}

fn open_stream(rate: u32, mut frames: Consumer<[f32; 2]>) -> Result<cpal::Stream> {
    let device = (cpal::default_host().default_output_device()).context("no audio output")?;
    let config = output_config(&device, rate)?;
    let channels = usize::from(config.channels);
    let mut linear = Linear::new(rate, config.sample_rate);
    let stream = device.build_output_stream(
        config,
        move |data: &mut [f32], _: &_| {
            for out in data.chunks_exact_mut(channels) {
                put(out, linear.next(&mut frames).unwrap_or_default());
            }
        },
        |_| {},
        None,
    )?;
    stream.play()?;
    Ok(stream)
}

/// Converts the input's rate to the output's a frame at a time, linearly, with no allocation.
struct Linear {
    /// Input frames per output frame.
    step: f32,
    /// The next output frame's place between `before` and `after`.
    at: f32,
    before: [f32; 2],
    after: [f32; 2],
}

impl Linear {
    fn new(from: u32, to: u32) -> Self {
        Self {
            step: from as f32 / to as f32,
            // The first output frame is the first input frame: both of its neighbours are read first.
            at: 2.0,
            before: [0.0; 2],
            after: [0.0; 2],
        }
    }

    /// `None` when the input has not pushed the frames it needs yet.
    fn next(&mut self, frames: &mut Consumer<[f32; 2]>) -> Option<[f32; 2]> {
        while self.at >= 1.0 {
            let after = frames.pop().ok()?;
            (self.before, self.after) = (self.after, after);
            self.at -= 1.0;
        }
        let [a, b] = [self.before, self.after];
        let frame = [0, 1].map(|c| a[c] + self.at * (b[c] - a[c]));
        self.at += self.step;
        Some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_half_the_rate_every_other_frame_is_played() {
        let (mut producer, mut consumer) = RingBuffer::new(8);
        for i in 0..8 {
            producer.push([i as f32; 2]).unwrap();
        }
        let mut linear = Linear::new(96_000, 48_000);

        let played: Vec<_> = std::iter::from_fn(|| linear.next(&mut consumer)).collect();

        assert_eq!(played, [[0.0; 2], [2.0; 2], [4.0; 2], [6.0; 2]]);
    }
}
