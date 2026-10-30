/// Levels summarise a side twenty times a second: enough to find its silences and draw it.
pub const LEVELS_PER_SECOND: u32 = 20;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Level {
    pub rms: f32,
    pub peak: f32,
}

/// Frames summarised by one level.
pub fn window(rate: u32) -> u64 {
    u64::from(rate / LEVELS_PER_SECOND)
}

/// Turns frames, as they come, into levels.
pub struct Meter {
    window: u64,
    frames: u64,
    squares: f64,
    peak: f32,
}

impl Meter {
    pub fn new(rate: u32) -> Self {
        Self {
            window: window(rate),
            frames: 0,
            squares: 0.0,
            peak: 0.0,
        }
    }

    pub fn push(&mut self, frames: &[[f32; 2]], levels: &mut Vec<Level>) {
        for [l, r] in frames {
            self.squares += f64::from(l * l + r * r) / 2.0;
            self.peak = self.peak.max(l.abs()).max(r.abs());
            self.frames += 1;
            if self.frames == self.window {
                let rms = (self.squares / self.frames as f64).sqrt() as f32;
                levels.push(Level {
                    rms,
                    peak: self.peak,
                });
                (self.frames, self.squares, self.peak) = (0, 0.0, 0.0);
            }
        }
    }
}

/// The loudest peak in each of `buckets` slices of a side, to draw it.
pub fn overview(levels: &[Level], buckets: usize) -> Vec<f32> {
    if levels.is_empty() || buckets == 0 {
        return Vec::new();
    }
    (0..buckets)
        .map(|b| {
            let slice = &levels[b * levels.len() / buckets
                ..((b + 1) * levels.len() / buckets).max(b * levels.len() / buckets + 1)];
            slice.iter().map(|l| l.peak).fold(0.0, f32::max)
        })
        .collect()
}
