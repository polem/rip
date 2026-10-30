//! `Store` on disk: `<library>/<album>/album.json` beside its sides' takes, 24-bit WAV each with its levels, and
//! tracks exported as tagged FLAC into the music folder.

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use flacenc::component::BitRepr;
use flacenc::error::{SourceError, Verify};
use flacenc::source::{Fill, Source};
use hound::{SampleFormat, WavIntoSamples, WavReader, WavSpec, WavWriter};
use rip_core::ports::{Store, TakeWriter};
use rip_core::{Album, Export, Level};

const BITS: u16 = 24;
const FULL_SCALE: f32 = ((1 << (BITS - 1)) - 1) as f32;

pub struct Files {
    library: PathBuf,
    music: PathBuf,
}

impl Files {
    pub fn new(library: impl Into<PathBuf>, music: impl Into<PathBuf>) -> Self {
        Self {
            library: library.into(),
            music: music.into(),
        }
    }

    fn folder(&self, album: &str) -> PathBuf {
        self.library.join(album)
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
            let json = entry?.path().join("album.json");
            if json.exists() {
                albums.push(
                    serde_json::from_slice(&fs::read(&json)?)
                        .with_context(|| json.display().to_string())?,
                );
            }
        }
        Ok(albums)
    }

    fn save(&self, album: &Album) -> Result<()> {
        let folder = self.folder(&album.id);
        fs::create_dir_all(&folder)?;
        // Renamed over the old one: a crash never leaves half an album.
        let temporary = folder.join("album.json.new");
        fs::write(&temporary, serde_json::to_vec_pretty(album)?)?;
        Ok(fs::rename(temporary, folder.join("album.json"))?)
    }

    fn delete(&self, album: &str) -> Result<()> {
        Ok(fs::remove_dir_all(self.folder(album))?)
    }

    fn record(&self, album: &str, file: &str, rate: u32) -> Result<Box<dyn TakeWriter>> {
        let path = self.folder(album).join(file);
        fs::create_dir_all(self.folder(album))?;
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
        let bytes = fs::read(levels_path(&self.folder(album).join(file)))?;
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

    fn remove_take(&self, album: &str, file: &str) -> Result<()> {
        let path = self.folder(album).join(file);
        fs::remove_file(levels_path(&path))?;
        Ok(fs::remove_file(path)?)
    }

    fn export(&self, album: &str, export: &Export) -> Result<()> {
        let mut reader = WavReader::open(self.folder(album).join(&export.file))?;
        let rate = reader.spec().sample_rate;
        reader.seek(u32::try_from(export.start)?)?;
        let source = Frames {
            samples: reader.into_samples(),
            left: usize::try_from(export.end - export.start)?,
            rate,
            buffer: Vec::new(),
        };
        let config = flacenc::config::Encoder::default()
            .into_verified()
            .map_err(|(_, e)| anyhow!("{e}"))?;
        let mut stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
            .map_err(|e| anyhow!("{e}"))?;
        // flacenc counts the last, shorter block in the minimum, which the format leaves out: decoders then take
        // the stream for a variable-blocksize one, and Apple's refuse it.
        (stream
            .stream_info_mut()
            .set_block_sizes(config.block_size, config.block_size))
        .map_err(|e| anyhow!("{e}"))?;
        let mut sink = flacenc::bitsink::ByteSink::new();
        stream.write(&mut sink).map_err(|e| anyhow!("{e}"))?;

        let path = self.music.join(&export.path);
        fs::create_dir_all(path.parent().context("no folder")?)?;
        fs::write(&path, sink.as_slice())?;
        let mut tag = metaflac::Tag::read_from_path(&path)?;
        for (key, value) in &export.tags {
            tag.set_vorbis(key.as_str(), vec![value.as_str()]);
        }
        Ok(tag.save()?)
    }
}

struct Take {
    wav: WavWriter<BufWriter<File>>,
    levels: BufWriter<File>,
}

impl TakeWriter for Take {
    fn write(&mut self, frames: &[[f32; 2]], levels: &[Level]) -> Result<()> {
        for sample in frames.as_flattened() {
            self.wav
                .write_sample((sample.clamp(-1.0, 1.0) * FULL_SCALE).round() as i32)?;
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

/// A track's frames, read from its take as the encoder asks for them.
struct Frames<R: std::io::Read> {
    samples: WavIntoSamples<R, i32>,
    left: usize,
    rate: u32,
    buffer: Vec<i32>,
}

impl<R: std::io::Read> Source for Frames<R> {
    fn channels(&self) -> usize {
        2
    }

    fn bits_per_sample(&self) -> usize {
        usize::from(BITS)
    }

    fn sample_rate(&self) -> usize {
        self.rate as usize
    }

    fn read_samples<F: Fill>(
        &mut self,
        block_size: usize,
        dest: &mut F,
    ) -> Result<usize, SourceError> {
        self.buffer.clear();
        for sample in self.samples.by_ref().take(2 * block_size.min(self.left)) {
            self.buffer
                .push(sample.map_err(|e| SourceError::from_io_error(std::io::Error::other(e)))?);
        }
        let read = self.buffer.len() / 2;
        self.buffer.truncate(2 * read);
        self.left -= read;
        dest.fill_interleaved(&self.buffer)?;
        Ok(read)
    }
}
