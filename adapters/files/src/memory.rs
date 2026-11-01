//! `Store` in memory, for a browser: the library's files by their path in it, laid out as `Files` lays them on disk,
//! read from the host's storage when first asked and handed back to it once changed; exported tracks are handed over.

use std::collections::{BTreeSet, HashMap};
use std::io::Cursor;
use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, ensure};
use rip_core::ports::{Encoder, Pcm, Processed, Store, TakeWriter};
use rip_core::sound::Processor;
use rip_core::{Album, Candidate, Export, Level, Second};

use crate::{CHUNK_FRAMES, COLLECTION, flac, levels, quantise, tag, wav};

type Load = Box<dyn Fn(&str) -> Result<Vec<u8>> + Send + Sync>;

pub struct Memory {
    library: Arc<Mutex<Library>>,
    load: Load,
    encoder: Box<dyn Encoder>,
}

#[derive(Default)]
struct Library {
    /// `None` until read from the host's storage.
    files: HashMap<String, Option<Arc<[u8]>>>,
    changed: BTreeSet<String>,
    exported: Vec<(String, Vec<u8>)>,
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
    /// Over the host's storage holding `stored`, each read by `load` when first asked.
    pub fn new(
        stored: impl IntoIterator<Item = String>,
        load: impl Fn(&str) -> Result<Vec<u8>> + Send + Sync + 'static,
    ) -> Self {
        let library = Library {
            files: stored.into_iter().map(|path| (path, None)).collect(),
            ..Library::default()
        };
        Self {
            library: Arc::new(Mutex::new(library)),
            load: Box::new(load),
            encoder: Box::new(encode_rust::Rust),
        }
    }

    /// The files changed since last asked, for the host to store: `None` for those removed.
    pub fn changed(&self) -> Vec<(String, Option<Arc<[u8]>>)> {
        let mut library = self.library.lock().unwrap();
        let changed = std::mem::take(&mut library.changed);
        (changed.into_iter())
            .map(|path| {
                let bytes = library.files.get(&path).cloned().flatten();
                (path, bytes)
            })
            .collect()
    }

    /// The tracks exported since last asked, by their path in the music folder.
    pub fn exported(&self) -> Vec<(String, Vec<u8>)> {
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
        let bytes: Arc<[u8]> = (self.load)(path)?.into();
        *file = Some(Arc::clone(&bytes));
        Ok(bytes)
    }

    fn put(&self, path: String, bytes: Vec<u8>) {
        self.library.lock().unwrap().put(path, bytes);
    }

    /// The take's rate and frames.
    fn spec(&self, album: &str, file: &str) -> Result<(u32, u64)> {
        let take = self.file(&format!("{album}/{file}"))?;
        if wav::is_wav(file) {
            return wav::spec(&take[..]);
        }
        flac::spec(&mut &take[..])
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
        let take = Cursor::new(self.file(&format!("{album}/{file}"))?);
        if wav::is_wav(file) {
            return wav::read(take, start, frames, at_once, chunk);
        }
        flac::read(Box::new(take), start, frames, at_once, chunk)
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
        let (mut kept, mut out) = (Vec::new(), Vec::new());
        let mut keep = |out: &mut Vec<[f32; 2]>| {
            measure(out);
            kept.append(out);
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
                keep(&mut out);
                Ok(())
            },
        )?;
        ensure!(read == frames, "the take ends before the track");
        processor.finish(&mut out);
        keep(&mut out);
        Ok(Box::new(Kept {
            memory: self,
            album: album.to_string(),
            rate,
            frames: kept,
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

/// A processed track, kept in memory until exported.
struct Kept<'a> {
    memory: &'a Memory,
    album: String,
    rate: u32,
    frames: Vec<[f32; 2]>,
}

impl Processed for Kept<'_> {
    fn export(self: Box<Self>, export: &Export, progress: &mut dyn FnMut(f32)) -> Result<()> {
        let mut source = Gained {
            frames: &self.frames,
            gain: export.gain,
            at: 0,
            progress,
            quantised: Vec::new(),
        };
        let encoded = (self.memory.encoder).encode(export.format, self.rate, &mut source)?;
        let cover = (export.cover.as_ref())
            .map(|cover| self.memory.file(&format!("{}/{cover}", self.album)))
            .transpose()?;
        let tagged = tag(
            export.format,
            encoded,
            &export.tags,
            cover.map(|c| c.to_vec()),
        )?;
        let path = format!("{}/{}", export.folder, export.name);
        self.memory
            .library
            .lock()
            .unwrap()
            .exported
            .push((path, tagged));
        Ok(())
    }
}

/// A kept track's frames times its gain, as they are asked for.
struct Gained<'a> {
    frames: &'a [[f32; 2]],
    gain: f32,
    at: usize,
    progress: &'a mut dyn FnMut(f32),
    quantised: Vec<[i32; 2]>,
}

impl Pcm for Gained<'_> {
    fn next(&mut self, frames: usize) -> Result<&[[i32; 2]]> {
        let end = (self.at + frames).min(self.frames.len());
        let gained = |s: f32| quantise(s * self.gain);
        self.quantised.clear();
        (self.quantised).extend(
            self.frames[self.at..end]
                .iter()
                .map(|[l, r]| [gained(*l), gained(*r)]),
        );
        self.at = end;
        (self.progress)(end as f32 / self.frames.len().max(1) as f32);
        Ok(&self.quantised)
    }
}
