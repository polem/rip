//! `Store` on disk: `<library>/<album>/album.json` beside its sides' takes, 24-bit FLAC each with its levels (WAV
//! for those recorded before #82), and tracks exported as tagged FLAC or ALAC into the music folder.

mod audio;
mod flac;
mod levels;
mod tags;

use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result, ensure};
use hound::WavReader;
use rip_core::ports::{Encoder, Pcm, Processed, Store, TakeWriter};
use rip_core::sound::Processor;
use rip_core::{Album, Candidate, Export, Level, Second};
use tempfile::NamedTempFile;

pub use audio::open_audio;
pub use tags::tag;

const BITS: u16 = 24;
const FULL_SCALE: f32 = ((1 << (BITS - 1)) - 1) as f32;
/// The prefix of the temporary files holding processed tracks until they are exported.
const PROCESSED: &str = ".processed-";
/// The user's Discogs collection, as last fetched, beside the albums' folders.
const COLLECTION: &str = "collection.json";
/// Frames handed at a time by `read`.
const CHUNK_FRAMES: usize = 4096;

pub struct Files {
    library: PathBuf,
    music: PathBuf,
    encoder: Box<dyn Encoder>,
    /// Held while a take's levels are measured again, so that two readers never write them at once.
    measuring: Mutex<()>,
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
        let library = library.into();
        // Left by an export the app was killed in: nothing else would ever remove them.
        for album in fs::read_dir(&library).into_iter().flatten().flatten() {
            for file in fs::read_dir(album.path()).into_iter().flatten().flatten() {
                if file.file_name().to_string_lossy().starts_with(PROCESSED) {
                    let _ = fs::remove_file(file.path());
                }
            }
        }
        Self {
            library,
            music: music.into(),
            encoder,
            measuring: Mutex::new(()),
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
        Ok(Box::new(Take {
            flac: flac::Writer::create(&path, rate)?,
            levels: BufWriter::new(File::create(levels::path(&path))?),
        }))
    }

    fn levels(&self, album: &str, file: &str) -> Result<Vec<Level>> {
        levels::read(self, album, file, &self.folder(album)?.join(file))
    }

    fn take_frames(&self, album: &str, file: &str) -> Result<u64> {
        Ok(spec(&self.folder(album)?.join(file))?.1)
    }

    fn read(
        &self,
        album: &str,
        file: &str,
        start: u64,
        frames: u64,
        chunk: &mut dyn FnMut(&[[f32; 2]]),
    ) -> Result<()> {
        let take = self.folder(album)?.join(file);
        read_take(&take, start, frames, CHUNK_FRAMES, &mut |frames| {
            chunk(frames);
            Ok(())
        })?;
        Ok(())
    }

    fn remove_take(&self, album: &str, file: &str) -> Result<()> {
        let path = self.folder(album)?.join(file);
        for file in [levels::path(&path), levels::old_path(&path), path] {
            match fs::remove_file(file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        Ok(())
    }

    fn process<'a>(
        &'a self,
        album: &str,
        export: &Export,
        measure: &mut dyn FnMut(&[[f32; 2]]),
    ) -> Result<Box<dyn Processed + 'a>> {
        let folder = self.folder(album)?;
        let take = folder.join(&export.file);
        let (rate, _) = spec(&take)?;
        let mut processor = Processor::new(rate, &export.sound);
        // As the chain leaves them, f32: times the gain later, they are to the bit what the chain with it gives.
        let mut kept = BufWriter::new(
            tempfile::Builder::new()
                .prefix(PROCESSED)
                .tempfile_in(&folder)?,
        );
        let mut out = Vec::new();
        let mut keep = |out: &mut Vec<[f32; 2]>| -> Result<()> {
            measure(out);
            for sample in out.as_flattened() {
                kept.write_all(&sample.to_le_bytes())?;
            }
            out.clear();
            Ok(())
        };
        let frames = export.end - export.start;
        // A second at a time: the declickers start their second channel's thread once per push, not per window.
        let read = read_take(&take, export.start, frames, rate as usize, &mut |frames| {
            processor.process(frames, &mut out);
            keep(&mut out)
        })?;
        ensure!(read == frames, "the take ends before the track");
        processor.finish(&mut out);
        keep(&mut out)?;
        let mut kept = kept.into_inner()?;
        kept.rewind()?;
        Ok(Box::new(Kept {
            files: self,
            folder,
            rate,
            kept: BufReader::new(kept),
            frames: usize::try_from(frames)?,
        }))
    }

    fn save_image(&self, album: &str, file: &str, jpeg: &[u8]) -> Result<()> {
        let folder = self.folder(album)?;
        fs::create_dir_all(&folder)?;
        Ok(fs::write(folder.join(file), jpeg)?)
    }

    fn remove_image(&self, album: &str, file: &str) -> Result<()> {
        match fs::remove_file(self.folder(album)?.join(file)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    fn save_log(&self, album: &str, file: &str, log: &[Second]) -> Result<()> {
        let path = self.folder(album)?.join(file).with_extension("log.json");
        Ok(fs::write(path, serde_json::to_vec_pretty(log)?)?)
    }

    fn collection(&self) -> Result<Vec<Candidate>> {
        match fs::read(self.library.join(COLLECTION)) {
            Ok(json) => Ok(serde_json::from_slice(&json)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.into()),
        }
    }

    fn save_collection(&self, collection: &[Candidate]) -> Result<()> {
        fs::create_dir_all(&self.library)?;
        // Renamed over the old one: a crash never leaves half a collection.
        let temporary = self.library.join(COLLECTION).with_extension("json.new");
        fs::write(&temporary, serde_json::to_vec(collection)?)?;
        Ok(fs::rename(temporary, self.library.join(COLLECTION))?)
    }
}

struct Take {
    flac: flac::Writer,
    levels: BufWriter<File>,
}

impl TakeWriter for Take {
    fn write(&mut self, frames: &[[f32; 2]], levels: &[Level]) -> Result<()> {
        (self.flac).write(frames.as_flattened().iter().map(|s| quantise(*s)))?;
        Ok(levels::write(&mut self.levels, levels)?)
    }

    fn flush(&mut self) -> Result<()> {
        self.flac.flush()?;
        Ok(self.levels.flush()?)
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        self.levels.flush()?;
        self.flac.finish()
    }
}

fn is_wav(take: &Path) -> bool {
    take.extension().is_some_and(|e| e == "wav")
}

/// The take's rate and readable frames.
fn spec(take: &Path) -> Result<(u32, u64)> {
    if !is_wav(take) {
        return flac::spec(take);
    }
    let wav = WavReader::open(take)?;
    Ok((wav.spec().sample_rate, wav.duration().into()))
}

/// Hands `frames` of `take` from frame `start` to `chunk`, `at_once` at a time: how many there were.
fn read_take(
    take: &Path,
    start: u64,
    frames: u64,
    at_once: usize,
    chunk: &mut dyn FnMut(&[[f32; 2]]) -> Result<()>,
) -> Result<u64> {
    if !is_wav(take) {
        return flac::read(take, start, frames, at_once, chunk);
    }
    let mut reader = WavReader::open(take)?;
    reader.seek(u32::try_from(start)?)?;
    let mut samples = reader.samples::<i32>().take(2 * usize::try_from(frames)?);
    let mut buffer = Vec::with_capacity(2 * at_once);
    let mut read = 0;
    loop {
        buffer.clear();
        for sample in samples.by_ref().take(2 * at_once) {
            buffer.push(sample? as f32 / FULL_SCALE);
        }
        if buffer.is_empty() {
            return Ok(read);
        }
        let frames = buffer.as_chunks::<2>().0;
        read += frames.len() as u64;
        chunk(frames)?;
    }
}

/// A processed track, kept in a temporary file of the album's folder until exported.
struct Kept<'a> {
    files: &'a Files,
    folder: PathBuf,
    rate: u32,
    kept: BufReader<NamedTempFile>,
    frames: usize,
}

impl Processed for Kept<'_> {
    fn export(self: Box<Self>, export: &Export, progress: &mut dyn FnMut(f32)) -> Result<()> {
        let mut source = Gained {
            kept: self.kept,
            gain: export.gain,
            frames: self.frames,
            left: self.frames,
            progress,
            bytes: Vec::new(),
            quantised: Vec::new(),
        };
        let encoded = (self.files.encoder).encode(export.format, self.rate, &mut source)?;
        let cover = match &export.cover {
            Some(cover) => Some(fs::read(self.folder.join(cover))?),
            None => None,
        };
        let tagged = tag(export.format, encoded, &export.tags, cover)?;
        let folder = self.files.music.join(&export.folder);
        fs::create_dir_all(&folder)?;
        Ok(fs::write(folder.join(&export.name), tagged)?)
    }
}

/// A kept track's frames times its gain, read as they are asked for.
struct Gained<'a> {
    kept: BufReader<NamedTempFile>,
    gain: f32,
    frames: usize,
    left: usize,
    progress: &'a mut dyn FnMut(f32),
    bytes: Vec<u8>,
    quantised: Vec<[i32; 2]>,
}

impl Pcm for Gained<'_> {
    fn next(&mut self, frames: usize) -> Result<&[[i32; 2]]> {
        let frames = frames.min(self.left);
        self.bytes.resize(8 * frames, 0);
        self.kept.read_exact(&mut self.bytes)?;
        self.left -= frames;
        let gained = |b: &[u8]| quantise(f32::from_le_bytes(b.try_into().unwrap()) * self.gain);
        self.quantised.clear();
        (self.quantised).extend(
            (self.bytes.as_chunks::<8>().0.iter()).map(|f| [gained(&f[..4]), gained(&f[4..])]),
        );
        (self.progress)(1.0 - self.left as f32 / self.frames.max(1) as f32);
        Ok(&self.quantised)
    }
}

fn quantise(sample: f32) -> i32 {
    (sample.clamp(-1.0, 1.0) * FULL_SCALE).round() as i32
}
