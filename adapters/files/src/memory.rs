//! `Store` in memory, for a browser: the library's files by their path in it, laid out as `Files` lays them on disk,
//! read from the host's storage when first asked and handed back to it once changed. Takes are read from the host
//! as they are decoded, and exports stream through files of the host's, so that neither has to fit in memory.

use std::collections::{BTreeSet, HashMap};
use std::io::{self, BufReader, BufWriter, Cursor, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, ensure};
use rip_core::ports::{Processed, Store, TakeWriter};
use rip_core::sound::Processor;
use rip_core::{Album, Candidate, Export, Level, Second};
use symphonia::core::io::MediaSource;

use crate::{CHUNK_FRAMES, COLLECTION, Gained, flac, levels, quantise, tag, wav};

/// The host's storage, by path: the library's files, and the export's.
pub trait Host: Send + Sync {
    fn size(&self, path: &str) -> Result<u64>;
    /// Fills `bytes` from `at`, short only at the end of the file: how many it read.
    fn read(&self, path: &str, at: u64, bytes: &mut [u8]) -> Result<usize>;
    fn write(&self, path: &str, at: u64, bytes: &[u8]) -> Result<()>;
}

/// The host's file the export keeps each processed track in, f32, one after another.
pub const PROCESSED: &str = ".export/processed";
/// The host's file the export encodes each track into, one after another: `exported` tells where.
pub const TRACKS: &str = ".export/tracks";

const BUFFER: usize = 1 << 20;

pub struct Memory {
    library: Arc<Mutex<Library>>,
    host: Arc<dyn Host>,
}

#[derive(Default)]
struct Library {
    /// `None` until read from the host's storage, and once handed back to it.
    files: HashMap<String, Option<Arc<[u8]>>>,
    changed: BTreeSet<String>,
    exported: Vec<(String, u64, u64)>,
}

impl Library {
    fn put(&mut self, path: String, bytes: Vec<u8>) {
        self.changed.insert(path.clone());
        self.files.insert(path, Some(bytes.into()));
    }

    fn remove(&mut self, path: &str) {
        if self.files.remove(path).is_some() {
            self.changed.insert(path.to_string());
        }
    }
}

impl Memory {
    /// Over the host's storage holding `stored`.
    pub fn new(stored: impl IntoIterator<Item = String>, host: impl Host + 'static) -> Self {
        let library = Library {
            files: stored.into_iter().map(|path| (path, None)).collect(),
            ..Library::default()
        };
        Self {
            library: Arc::new(Mutex::new(library)),
            host: Arc::new(host),
        }
    }

    /// The files changed since last asked, for the host to store, then read back from it: `None` for those removed.
    pub fn changed(&self) -> Vec<(String, Option<Arc<[u8]>>)> {
        let mut library = self.library.lock().unwrap();
        let changed = std::mem::take(&mut library.changed);
        (changed.into_iter())
            .map(|path| {
                let bytes = library.files.get_mut(&path).and_then(Option::take);
                (path, bytes)
            })
            .collect()
    }

    /// The tracks exported since last asked: their path in the music folder, and where they are in `TRACKS` and
    /// how long.
    pub fn exported(&self) -> Vec<(String, u64, u64)> {
        std::mem::take(&mut self.library.lock().unwrap().exported)
    }

    /// The file at `path` in the library.
    pub fn file(&self, path: &str) -> Result<Arc<[u8]>> {
        let mut library = self.library.lock().unwrap();
        let file = library
            .files
            .get_mut(path)
            .with_context(|| format!("no {path}"))?;
        if let Some(bytes) = file {
            return Ok(Arc::clone(bytes));
        }
        let mut bytes = vec![0; usize::try_from(self.host.size(path)?)?];
        HostFile::new(&self.host, path, 0).read_exact(&mut bytes)?;
        let bytes: Arc<[u8]> = bytes.into();
        *file = Some(Arc::clone(&bytes));
        Ok(bytes)
    }

    fn put(&self, path: String, bytes: Vec<u8>) {
        self.library.lock().unwrap().put(path, bytes);
    }

    /// The file at `path` in the library, read as it is asked for unless still in memory.
    fn open(&self, path: &str) -> Result<Box<dyn MediaSource>> {
        let library = self.library.lock().unwrap();
        Ok(
            match library
                .files
                .get(path)
                .with_context(|| format!("no {path}"))?
            {
                Some(bytes) => Box::new(Cursor::new(Arc::clone(bytes))),
                None => Box::new(HostFile::new(&self.host, path, 0)),
            },
        )
    }

    /// The take's rate and frames.
    fn spec(&self, album: &str, file: &str) -> Result<(u32, u64)> {
        let mut take = self.open(&format!("{album}/{file}"))?;
        if wav::is_wav(file) {
            return wav::spec(BufReader::new(take));
        }
        flac::spec(&mut take)
    }

    fn read_take(
        &self,
        album: &str,
        file: &str,
        start: u64,
        frames: u64,
        at_once: usize,
        chunk: &mut dyn FnMut(&[[f32; 2]]) -> Result<()>,
    ) -> Result<u64> {
        let take = self.open(&format!("{album}/{file}"))?;
        if wav::is_wav(file) {
            return wav::read(BufReader::new(take), start, frames, at_once, chunk);
        }
        flac::read(take, start, frames, at_once, chunk)
    }

    fn album_at(&self, path: &str) -> Result<Album> {
        serde_json::from_slice(&self.file(path)?).with_context(|| path.to_string())
    }
}

/// The file beside `file` of `album`, named after it with `extension`.
fn beside(album: &str, file: &str, extension: &str) -> String {
    let path = Path::new(album).join(file).with_extension(extension);
    path.to_string_lossy().into_owned()
}

impl Store for Memory {
    fn albums(&self) -> Result<Vec<Album>> {
        let paths: Vec<_> = (self.library.lock().unwrap().files.keys())
            .filter(|p| p.ends_with("/album.json"))
            .cloned()
            .collect();
        // One unreadable album would otherwise hide every other.
        Ok(paths.iter().filter_map(|p| self.album_at(p).ok()).collect())
    }

    fn album(&self, id: &str) -> Result<Album> {
        self.album_at(&format!("{id}/album.json"))
            .with_context(|| format!("no album {id}"))
    }

    fn save(&self, album: &Album) -> Result<()> {
        let json = serde_json::to_vec_pretty(album)?;
        self.put(format!("{}/album.json", album.id), json);
        Ok(())
    }

    fn delete(&self, album: &str) -> Result<()> {
        let mut library = self.library.lock().unwrap();
        let prefix = format!("{album}/");
        let paths: Vec<_> = (library.files.keys())
            .filter(|p| p.starts_with(&prefix))
            .cloned()
            .collect();
        for path in paths {
            library.remove(&path);
        }
        Ok(())
    }

    fn record(&self, album: &str, file: &str, rate: u32) -> Result<Box<dyn TakeWriter>> {
        Ok(Box::new(Take {
            library: Arc::clone(&self.library),
            take: format!("{album}/{file}"),
            levels_file: beside(album, file, "levels2"),
            flac: flac::Writer::create(Cursor::new(Vec::new()), rate)?,
            levels: Vec::new(),
        }))
    }

    fn levels(&self, album: &str, file: &str) -> Result<Vec<Level>> {
        Ok(levels::parse(&self.file(&beside(album, file, "levels2"))?))
    }

    fn take_frames(&self, album: &str, file: &str) -> Result<u64> {
        Ok(self.spec(album, file)?.1)
    }

    fn read(
        &self,
        album: &str,
        file: &str,
        start: u64,
        frames: u64,
        chunk: &mut dyn FnMut(&[[f32; 2]]),
    ) -> Result<()> {
        self.read_take(album, file, start, frames, CHUNK_FRAMES, &mut |frames| {
            chunk(frames);
            Ok(())
        })?;
        Ok(())
    }

    fn remove_take(&self, album: &str, file: &str) -> Result<()> {
        let mut library = self.library.lock().unwrap();
        library.remove(&format!("{album}/{file}"));
        library.remove(&beside(album, file, "levels2"));
        Ok(())
    }

    fn process<'a>(
        &'a self,
        album: &str,
        export: &Export,
        measure: &mut dyn FnMut(&[[f32; 2]]),
    ) -> Result<Box<dyn Processed + 'a>> {
        let (rate, _) = self.spec(album, &export.file)?;
        let mut processor = Processor::new(rate, &export.sound);
        let at = self.host.size(PROCESSED)?;
        let mut kept = BufWriter::with_capacity(BUFFER, HostFile::new(&self.host, PROCESSED, at));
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
        let read = self.read_take(
            album,
            &export.file,
            export.start,
            frames,
            rate as usize,
            &mut |frames| {
                processor.process(frames, &mut out);
                keep(&mut out)
            },
        )?;
        ensure!(read == frames, "the take ends before the track");
        processor.finish(&mut out);
        keep(&mut out)?;
        kept.flush()?;
        Ok(Box::new(Kept {
            memory: self,
            album: album.to_string(),
            rate,
            at,
            frames,
        }))
    }

    fn save_image(&self, album: &str, file: &str, jpeg: &[u8]) -> Result<()> {
        self.put(format!("{album}/{file}"), jpeg.to_vec());
        Ok(())
    }

    fn remove_image(&self, album: &str, file: &str) -> Result<()> {
        self.library
            .lock()
            .unwrap()
            .remove(&format!("{album}/{file}"));
        Ok(())
    }

    fn save_log(&self, album: &str, file: &str, log: &[Second]) -> Result<()> {
        self.put(
            beside(album, file, "log.json"),
            serde_json::to_vec_pretty(log)?,
        );
        Ok(())
    }

    fn collection(&self) -> Result<Vec<Candidate>> {
        if !self.library.lock().unwrap().files.contains_key(COLLECTION) {
            return Ok(Vec::new());
        }
        Ok(serde_json::from_slice(&self.file(COLLECTION)?)?)
    }

    fn save_collection(&self, collection: &[Candidate]) -> Result<()> {
        self.put(COLLECTION.to_string(), serde_json::to_vec(collection)?);
        Ok(())
    }
}

struct Take {
    library: Arc<Mutex<Library>>,
    take: String,
    levels_file: String,
    flac: flac::Writer<Cursor<Vec<u8>>>,
    levels: Vec<u8>,
}

impl TakeWriter for Take {
    fn write(&mut self, frames: &[[f32; 2]], levels: &[Level]) -> Result<()> {
        (self.flac).write(frames.as_flattened().iter().map(|s| quantise(*s)))?;
        Ok(levels::write(&mut self.levels, levels)?)
    }

    /// The take is readable once finished only: copied at each flush, it would cost as much as itself every second.
    fn flush(&mut self) -> Result<()> {
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<()> {
        let flac = self.flac.finish()?.into_inner();
        let mut library = self.library.lock().unwrap();
        library.put(self.levels_file, self.levels);
        library.put(self.take, flac);
        Ok(())
    }
}

/// A processed track, kept in `PROCESSED` from `at` until exported.
struct Kept<'a> {
    memory: &'a Memory,
    album: String,
    rate: u32,
    at: u64,
    frames: u64,
}

impl Processed for Kept<'_> {
    fn export(self: Box<Self>, export: &Export, progress: &mut dyn FnMut(f32)) -> Result<()> {
        let host = &self.memory.host;
        let kept = BufReader::with_capacity(BUFFER, HostFile::new(host, PROCESSED, self.at));
        let mut source = Gained::new(kept, export.gain, usize::try_from(self.frames)?, progress);
        let cover = (export.cover.as_ref())
            .map(|cover| self.memory.file(&format!("{}/{cover}", self.album)))
            .transpose()?;
        let tagged = |file| {
            tag(
                export.format,
                file,
                &export.tags,
                cover.as_ref().map(|c| c.to_vec()),
            )
        };
        let at = host.size(TRACKS)?;
        let mut out = BufWriter::with_capacity(BUFFER, HostFile::new(host, TRACKS, at));
        encode_rust::stream(
            export.format,
            self.rate,
            &mut source,
            self.frames,
            &tagged,
            &mut out,
        )?;
        out.flush()?;
        let path = format!("{}/{}", export.folder, export.name);
        let size = host.size(TRACKS)? - at;
        (self.memory.library.lock().unwrap().exported).push((path, at, size));
        Ok(())
    }
}

/// The host's file from `base` on, read and written as a file of its own.
struct HostFile {
    host: Arc<dyn Host>,
    path: String,
    base: u64,
    at: u64,
}

impl HostFile {
    fn new(host: &Arc<dyn Host>, path: &str, base: u64) -> Self {
        Self {
            host: Arc::clone(host),
            path: path.to_string(),
            base,
            at: 0,
        }
    }

    fn size(&self) -> io::Result<u64> {
        let size = self.host.size(&self.path).map_err(io::Error::other)?;
        Ok(size.saturating_sub(self.base))
    }
}

impl Read for HostFile {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let read =
            (self.host.read(&self.path, self.base + self.at, bytes)).map_err(io::Error::other)?;
        self.at += read as u64;
        Ok(read)
    }
}

impl Write for HostFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        (self.host.write(&self.path, self.base + self.at, bytes)).map_err(io::Error::other)?;
        self.at += bytes.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for HostFile {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => self.size()?.checked_add_signed(by),
        };
        self.at = at.ok_or_else(|| io::Error::other("seek before the start"))?;
        Ok(self.at)
    }
}

impl MediaSource for HostFile {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        self.size().ok()
    }
}
