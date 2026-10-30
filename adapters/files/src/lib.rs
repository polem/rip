//! `Store` on disk: `<library>/<album>/album.json` beside its sides' takes, 24-bit WAV each with its levels, and
//! tracks exported as tagged FLAC or ALAC into the music folder.

mod tags;

use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use hound::{SampleFormat, WavIntoSamples, WavReader, WavSpec, WavWriter};
use rip_core::ports::{Encoder, Pcm, Store, TakeWriter};
use rip_core::sound::{Processor, normalising_gain};
use rip_core::{Album, Export, Level, Second};

pub use tags::tag;

const BITS: u16 = 24;
const FULL_SCALE: f32 = ((1 << (BITS - 1)) - 1) as f32;
/// Frames handed at a time by `read`.
const CHUNK_FRAMES: usize = 4096;

pub struct Files {
    library: PathBuf,
    music: PathBuf,
    encoder: Box<dyn Encoder>,
}

impl Files {
    pub fn new(library: impl Into<PathBuf>, music: impl Into<PathBuf>) -> Self {
        Self::with_encoder(library, music, Box::new(encode_rust::Rust))
    }

    pub fn with_encoder(
        library: impl Into<PathBuf>,
        music: impl Into<PathBuf>,
        encoder: Box<dyn Encoder>,
    ) -> Self {
        Self {
            library: library.into(),
            music: music.into(),
            encoder,
        }
    }

    /// An album's folder, its id a plain name: never the library itself nor a path out of it.
    fn folder(&self, album: &str) -> Result<PathBuf> {
        let plain =
            !album.is_empty() && album != "." && album != ".." && !album.contains(['/', '\\']);
        ensure!(plain, "no album {album:?}");
        Ok(self.library.join(album))
    }

    fn read(json: &Path) -> Result<Album> {
        serde_json::from_slice(&fs::read(json)?).with_context(|| json.display().to_string())
    }
}

/// A take's levels beside it: `side-a.levels` for `side-a.wav`.
fn levels_path(take: &Path) -> PathBuf {
    take.with_extension("levels")
}

impl Store for Files {
    fn albums(&self) -> Result<Vec<Album>> {
        let Ok(entries) = fs::read_dir(&self.library) else {
            return Ok(Vec::new());
        };
        let mut albums = Vec::new();
        for entry in entries {
            // One unreadable album would otherwise hide every other.
            if let Ok(album) = Self::read(&entry?.path().join("album.json")) {
                albums.push(album);
            }
        }
        Ok(albums)
    }

    fn save(&self, album: &Album) -> Result<()> {
        let folder = self.folder(&album.id)?;
        fs::create_dir_all(&folder)?;
        // Renamed over the old one: a crash never leaves half an album.
        let temporary = folder.join("album.json.new");
        fs::write(&temporary, serde_json::to_vec_pretty(album)?)?;
        Ok(fs::rename(temporary, folder.join("album.json"))?)
    }

    fn album(&self, id: &str) -> Result<Album> {
        Self::read(&self.folder(id)?.join("album.json")).with_context(|| format!("no album {id}"))
    }

    fn delete(&self, album: &str) -> Result<()> {
        Ok(fs::remove_dir_all(self.folder(album)?)?)
    }

    fn record(&self, album: &str, file: &str, rate: u32) -> Result<Box<dyn TakeWriter>> {
        let folder = self.folder(album)?;
        fs::create_dir_all(&folder)?;
        let path = folder.join(file);
        let spec = WavSpec {
            channels: 2,
            sample_rate: rate,
            bits_per_sample: BITS,
            sample_format: SampleFormat::Int,
        };
        Ok(Box::new(Take {
            wav: WavWriter::create(&path, spec)?,
            levels: BufWriter::new(File::create(levels_path(&path))?),
        }))
    }

    fn levels(&self, album: &str, file: &str) -> Result<Vec<Level>> {
        let bytes = fs::read(levels_path(&self.folder(album)?.join(file)))?;
        let f32_at = |b: &[u8]| f32::from_le_bytes(b.try_into().unwrap());
        Ok(bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| Level {
                rms: f32_at(&b[..4]),
                peak: f32_at(&b[4..]),
            })
            .collect())
    }

    fn take_frames(&self, album: &str, file: &str) -> Result<u64> {
        Ok(WavReader::open(self.folder(album)?.join(file))?
            .duration()
            .into())
    }

    fn read(
        &self,
        album: &str,
        file: &str,
        start: u64,
        frames: u64,
        chunk: &mut dyn FnMut(&[[f32; 2]]),
    ) -> Result<()> {
        let mut reader = WavReader::open(self.folder(album)?.join(file))?;
        reader.seek(u32::try_from(start)?)?;
        let mut samples = reader.samples::<i32>().take(2 * usize::try_from(frames)?);
        let mut buffer = Vec::with_capacity(2 * CHUNK_FRAMES);
        loop {
            buffer.clear();
            for sample in samples.by_ref().take(2 * CHUNK_FRAMES) {
                buffer.push(sample? as f32 / FULL_SCALE);
            }
            if buffer.is_empty() {
                return Ok(());
            }
            chunk(buffer.as_chunks::<2>().0);
        }
    }

    fn remove_take(&self, album: &str, file: &str) -> Result<()> {
        let path = self.folder(album)?.join(file);
        for file in [levels_path(&path), path] {
            match fs::remove_file(file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        Ok(())
    }

    fn export(&self, album: &str, export: &Export) -> Result<()> {
        let take = self.folder(album)?.join(&export.file);
        let frames = |processor| Frames::open(&take, export, processor);
        let rate = WavReader::open(&take)?.spec().sample_rate;
        let gain = if export.sound.normalise {
            let mut measured = frames(Processor::new(rate, &export.sound))?;
            let mut peak = 0f32;
            loop {
                let block = measured.next_processed(CHUNK_FRAMES)?;
                if block.is_empty() {
                    // An unbounded peak would normalise the track to silence without a word.
                    ensure!(
                        peak.is_finite(),
                        "the sound processing diverged on {}",
                        export.name
                    );
                    break normalising_gain(peak);
                }
                peak = (block.as_flattened().iter()).fold(peak, |p, x| p.max(x.abs()));
            }
        } else {
            1.0
        };
        let mut source = frames(Processor::new(rate, &export.sound).with_gain(gain))?;
        let encoded = self.encoder.encode(export.format, rate, &mut source)?;
        let cover = match &export.cover {
            Some(cover) => Some(fs::read(self.folder(album)?.join(cover))?),
            None => None,
        };
        let tagged = tag(export.format, encoded, &export.tags, cover)?;
        let folder = self.music.join(&export.folder);
        fs::create_dir_all(&folder)?;
        Ok(fs::write(folder.join(&export.name), tagged)?)
    }

    fn save_image(&self, album: &str, file: &str, jpeg: &[u8]) -> Result<()> {
        let folder = self.folder(album)?;
        fs::create_dir_all(&folder)?;
        Ok(fs::write(folder.join(file), jpeg)?)
    }

    fn save_log(&self, album: &str, file: &str, log: &[Second]) -> Result<()> {
        let path = self.folder(album)?.join(file).with_extension("log.json");
        Ok(fs::write(path, serde_json::to_vec_pretty(log)?)?)
    }
}

struct Take {
    wav: WavWriter<BufWriter<File>>,
    levels: BufWriter<File>,
}

impl TakeWriter for Take {
    fn write(&mut self, frames: &[[f32; 2]], levels: &[Level]) -> Result<()> {
        for sample in frames.as_flattened() {
            self.wav.write_sample(quantise(*sample))?;
        }
        for level in levels {
            self.levels.write_all(&level.rms.to_le_bytes())?;
            self.levels.write_all(&level.peak.to_le_bytes())?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        self.wav.flush()?;
        Ok(self.levels.flush()?)
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        self.levels.flush()?;
        Ok(self.wav.finalize()?)
    }
}

/// A track's processed frames, read from its take as they are asked for: the take is never loaded whole.
struct Frames {
    samples: WavIntoSamples<BufReader<File>, i32>,
    left: usize,
    processor: Processor,
    read: Vec<[f32; 2]>,
    processed: Vec<[f32; 2]>,
    taken: usize,
    quantised: Vec<[i32; 2]>,
}

impl Frames {
    fn open(take: &Path, export: &Export, processor: Processor) -> Result<Self> {
        let mut reader = WavReader::open(take)?;
        reader.seek(u32::try_from(export.start)?)?;
        Ok(Self {
            samples: reader.into_samples(),
            left: usize::try_from(export.end - export.start)?,
            processor,
            read: Vec::new(),
            processed: Vec::new(),
            taken: 0,
            quantised: Vec::new(),
        })
    }

    /// Up to `frames` next processed frames: none once the track is over.
    fn next_processed(&mut self, frames: usize) -> Result<&[[f32; 2]]> {
        self.processed.drain(..self.taken);
        while self.processed.len() < frames && self.left > 0 {
            self.read.clear();
            let mut samples = self.samples.by_ref().take(2 * CHUNK_FRAMES.min(self.left));
            while let (Some(l), Some(r)) = (samples.next(), samples.next()) {
                self.read
                    .push([l? as f32 / FULL_SCALE, r? as f32 / FULL_SCALE]);
            }
            ensure!(!self.read.is_empty(), "the take ends before the track");
            self.left -= self.read.len();
            self.processor.process(&self.read, &mut self.processed);
            if self.left == 0 {
                self.processor.finish(&mut self.processed);
            }
        }
        self.taken = frames.min(self.processed.len());
        Ok(&self.processed[..self.taken])
    }
}

impl Pcm for Frames {
    fn next(&mut self, frames: usize) -> Result<&[[i32; 2]]> {
        self.next_processed(frames)?;
        self.quantised.clear();
        (self.quantised).extend(self.processed[..self.taken].iter().map(|f| f.map(quantise)));
        Ok(&self.quantised)
    }
}

fn quantise(sample: f32) -> i32 {
    (sample.clamp(-1.0, 1.0) * FULL_SCALE).round() as i32
}
