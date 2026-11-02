//! The ripper for a browser's Web Worker: its library in memory over the worker's storage, its catalogues through
//! the web app's server, its sides from audio files or the frames the page recorded.

use std::cell::RefCell;
use std::io::{BufReader, Read};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use anyhow::{Result, anyhow, bail, ensure};
use js_sys::{Array, JSON, Uint8Array};
use rip_core::ports::{Audio, Capture, Catalog, Glitches, Input, Opened, Store};
use rip_core::{Album, Candidate, Criteria, Field, Format, Release, Sound, Source, TrackWav};
use rtrb::Producer;
use serde::Serialize;
use store_files::{Host, Memory, decode_audio};
use wasm_bindgen::prelude::*;
use web_sys::{UrlSearchParams, XmlHttpRequest, XmlHttpRequestResponseType};

type JsResult<T> = Result<T, JsError>;

fn fail(e: anyhow::Error) -> JsError {
    JsError::new(&format!("{e:#}"))
}

/// Through JSON: an export's fingerprint, a `u64`, is no JavaScript number, which the page never reads anyway.
fn to_js<T: Serialize>(value: &T) -> JsResult<JsValue> {
    JSON::parse(&serde_json::to_string(value)?).map_err(|e| fail(from_js(e)))
}

fn album(album: Result<Album>) -> JsResult<JsValue> {
    to_js(&album.map_err(fail)?)
}

fn from_js(e: JsValue) -> anyhow::Error {
    anyhow!("{}", e.as_string().unwrap_or_else(|| format!("{e:?}")))
}

#[wasm_bindgen]
pub struct Rip {
    ripper: rip_core::Ripper,
    store: Arc<Memory>,
    playing: RefCell<Option<TrackWav>>,
}

#[wasm_bindgen]
impl Rip {
    /// Over the worker's storage holding `stored`.
    #[wasm_bindgen(constructor)]
    pub fn new(stored: Vec<String>, storage: Storage) -> JsResult<Rip> {
        console_error_panic_hook::set_once();
        let store = Arc::new(Memory::new(stored, Worker(storage)));
        let catalogs: Vec<Arc<dyn Catalog>> = vec![
            Arc::new(Server(Source::Discogs)),
            Arc::new(Server(Source::MusicBrainz)),
        ];
        let ripper = rip_core::Ripper::new(Arc::new(NoInput), store.clone(), catalogs, None)
            .map_err(fail)?;
        Ok(Rip {
            ripper,
            store,
            playing: RefCell::default(),
        })
    }

    /// The files the worker's storage holds elsewhere than at their path since last asked, as `[at, path]`: the
    /// worker moves them there.
    pub fn moved(&self) -> Array {
        (self.store.moved().into_iter())
            .map(|(at, path)| Array::of2(&at.into(), &path.into()))
            .collect()
    }

    /// The files changed since last asked, as `[path, bytes]`, `bytes` null for those removed: the worker stores
    /// them.
    pub fn changed(&self) -> Array {
        (self.store.changed().into_iter())
            .map(|(path, bytes)| {
                let bytes = bytes.map_or(JsValue::NULL, |b| Uint8Array::from(&b[..]).into());
                Array::of2(&path.into(), &bytes)
            })
            .collect()
    }

    pub fn albums(&self) -> JsResult<JsValue> {
        to_js(&self.ripper.albums().map_err(fail)?)
    }

    pub fn album(&self, id: &str) -> JsResult<JsValue> {
        album(self.store.album(id))
    }

    pub fn create_album(&self) -> JsResult<JsValue> {
        album(self.ripper.create_album())
    }

    pub fn delete_album(&self, id: &str) -> JsResult<()> {
        self.ripper.delete_album(id).map_err(fail)
    }

    /// `field` as the album's JSON names it: `Artist`, `CatalogueNumber`.
    pub fn set_field(&self, id: &str, field: JsValue, value: String) -> JsResult<JsValue> {
        let field: Field = serde_wasm_bindgen::from_value(field)?;
        album(self.ripper.set_field(id, field, value))
    }

    pub fn set_format(&self, id: &str, format: JsValue) -> JsResult<JsValue> {
        let format: Format = serde_wasm_bindgen::from_value(format)?;
        album(self.ripper.set_format(id, format))
    }

    /// Decodes the storage's `file`, named with `extension`, into a new side of `album`, split into tracks, its take
    /// written to the storage's `TAKE`.
    pub fn import_side(
        &self,
        id: &str,
        file: &str,
        extension: Option<String>,
    ) -> JsResult<JsValue> {
        let audio = decode_audio(self.store.host_file(file), extension.as_deref());
        self.take(id, audio)
    }

    /// Makes the storage's `file`, frames as interleaved stereo `f32` at `rate`, a new side of `album`, split into
    /// tracks, its take written to the storage's `TAKE`.
    pub fn record_side(&self, id: &str, rate: u32, file: &str) -> JsResult<JsValue> {
        let mut file = BufReader::with_capacity(1 << 20, self.store.host_file(file));
        let mut bytes = vec![0; 8 * 4096];
        let pcm = std::iter::from_fn(move || {
            let mut read = 0;
            while read < bytes.len() {
                match file.read(&mut bytes[read..]) {
                    Ok(0) => break,
                    Ok(n) => read += n,
                    Err(e) => return Some(Err(e.into())),
                }
            }
            let sample = |b: &[u8]| f32::from_le_bytes(b.try_into().unwrap());
            let frames: Vec<_> = (bytes[..read].as_chunks::<8>().0.iter())
                .map(|f| [sample(&f[..4]), sample(&f[4..])])
                .collect();
            (!frames.is_empty()).then_some(Ok(frames))
        });
        let audio = Audio {
            rate,
            frames: None,
            lossy: false,
            pcm: Box::new(pcm),
        };
        self.take(id, Ok(audio))
    }

    fn take(&self, id: &str, audio: Result<Audio>) -> JsResult<JsValue> {
        self.ripper
            .import_side(id, audio.map_err(fail)?)
            .map_err(fail)?;
        // Without threads the take was written as it was imported: stopping only hands its side over.
        album(self.ripper.stop())
    }

    pub fn delete_side(&self, id: &str, side: usize) -> JsResult<JsValue> {
        album(self.ripper.delete_side(id, side))
    }

    /// The side's loudness from frame `from` to `to`, in `buckets`.
    pub fn overview(
        &self,
        id: &str,
        side: usize,
        from: u64,
        to: u64,
        buckets: usize,
    ) -> JsResult<Vec<f32>> {
        self.ripper
            .overview(id, side, from, to, buckets)
            .map_err(fail)
    }

    pub fn auto_split(&self, id: &str, side: usize) -> JsResult<JsValue> {
        album(self.ripper.auto_split(id, side))
    }

    pub fn resplit(&self, id: &str, side: usize, count: Option<usize>) -> JsResult<JsValue> {
        album(self.ripper.resplit(id, side, count))
    }

    pub fn split_at(&self, id: &str, side: usize, frame: u64) -> JsResult<JsValue> {
        album(self.ripper.split_at(id, side, frame))
    }

    pub fn move_cut(&self, id: &str, side: usize, cut: usize, frame: u64) -> JsResult<JsValue> {
        album(self.ripper.move_cut(id, side, cut, frame))
    }

    pub fn trim(
        &self,
        id: &str,
        side: usize,
        track: usize,
        start: Option<u64>,
        end: Option<u64>,
    ) -> JsResult<JsValue> {
        album(self.ripper.trim(id, side, track, start, end))
    }

    pub fn merge_with_next(&self, id: &str, side: usize, track: usize) -> JsResult<JsValue> {
        album(self.ripper.merge_with_next(id, side, track))
    }

    pub fn remove_track(&self, id: &str, side: usize, track: usize) -> JsResult<JsValue> {
        album(self.ripper.remove_track(id, side, track))
    }

    pub fn set_track_title(
        &self,
        id: &str,
        side: usize,
        track: usize,
        title: String,
    ) -> JsResult<JsValue> {
        album(self.ripper.set_track_title(id, side, track, title))
    }

    /// The album's sound, or the track's own when `side` and `track` are given: `sound` null brings back the
    /// default, or the album's for a track.
    pub fn set_sound(
        &self,
        id: &str,
        side: Option<usize>,
        track: Option<usize>,
        sound: JsValue,
    ) -> JsResult<JsValue> {
        let sound: Option<Sound> = serde_wasm_bindgen::from_value(sound)?;
        album(self.ripper.set_sound(id, side.zip(track), sound))
    }

    /// Encodes and tags the tracks one after another into the storage's `TRACKS`: each as `[path, at, size]`, by its
    /// path in the music folder.
    pub fn export(&self, id: &str) -> JsResult<Array> {
        self.ripper.export(id).map_err(fail)?;
        Ok((self.store.exported().into_iter())
            .map(|(path, at, size)| {
                Array::of3(&path.into(), &(at as f64).into(), &(size as f64).into())
            })
            .collect())
    }

    /// Each track's share done of the album's running export, or of its last one.
    pub fn export_progress(&self, id: &str) -> Option<Vec<f32>> {
        self.ripper.export_progress(id).map(|p| p.tracks)
    }

    /// Starts playing the track through its sound, or only what its declick removes when `clicks`: `play_read`
    /// hands its frames.
    pub fn play(&self, id: &str, side: usize, track: usize, clicks: bool) -> JsResult<()> {
        let wav = (self.ripper.track_wav(id, side, track, TrackWav::HEADER)).map_err(fail)?;
        *self.playing.borrow_mut() = Some(if clicks { wav.removed_clicks() } else { wav });
        Ok(())
    }

    /// The next `blocks` tenths of a second of the track playing, as interleaved stereo `i16`: none once it is over.
    pub fn play_read(&self, blocks: usize) -> JsResult<Vec<u8>> {
        let mut playing = self.playing.borrow_mut();
        let wav = playing
            .as_mut()
            .ok_or_else(|| JsError::new("nothing is playing"))?;
        let mut bytes = Vec::new();
        for _ in 0..blocks {
            let read = wav.read().map_err(fail)?;
            if read.is_empty() {
                break;
            }
            bytes.extend(read);
        }
        Ok(bytes)
    }

    /// The catalogues searches go to, by name: `Discogs`, `MusicBrainz`.
    pub fn set_sources(&self, sources: JsValue) -> JsResult<()> {
        self.ripper
            .set_sources(serde_wasm_bindgen::from_value(sources)?);
        Ok(())
    }

    /// The sound a new album starts with.
    pub fn default_sound(&self) -> JsResult<JsValue> {
        to_js(&Sound::default())
    }

    /// The searched catalogues' releases matching what is given, interleaved.
    #[allow(clippy::too_many_arguments)]
    pub fn search(
        &self,
        artist: Option<String>,
        title: Option<String>,
        label: Option<String>,
        catalogue_number: Option<String>,
        barcode: Option<String>,
        year: Option<String>,
    ) -> JsResult<JsValue> {
        let criteria = Criteria {
            artist,
            title,
            label,
            catalogue_number,
            barcode,
            year,
        };
        to_js(&self.ripper.search(&[criteria]).map_err(fail)?)
    }

    pub fn apply_release(&self, id: &str, source: JsValue, release: &str) -> JsResult<JsValue> {
        let source: Source = serde_wasm_bindgen::from_value(source)?;
        album(self.ripper.apply_release(id, source, release))
    }

    pub fn undo_release(&self, id: &str) -> JsResult<JsValue> {
        album(self.ripper.undo_release(id))
    }
}

/// Ends the side the page records, as the ripper ends its own: on `seconds` of silence after music, never for 0.
#[wasm_bindgen]
pub struct SilenceStop(rip_core::ripper::SilenceStop);

#[wasm_bindgen]
impl SilenceStop {
    #[wasm_bindgen(constructor)]
    pub fn new(rate: u32, seconds: u32) -> SilenceStop {
        SilenceStop(rip_core::ripper::SilenceStop::new(rate, seconds))
    }

    /// Whether the recording ends with `frames`, interleaved stereo.
    pub fn push(&mut self, frames: &[f32]) -> bool {
        self.0.push(frames.as_chunks::<2>().0)
    }
}

#[wasm_bindgen]
extern "C" {
    /// The worker's storage, read synchronously from snapshots of the library's files and written synchronously
    /// through OPFS sync access handles for an export's.
    pub type Storage;

    #[wasm_bindgen(method, catch)]
    fn size(this: &Storage, path: &str) -> Result<f64, JsValue>;

    #[wasm_bindgen(method, catch)]
    fn read(this: &Storage, path: &str, at: f64, bytes: &mut [u8]) -> Result<f64, JsValue>;

    #[wasm_bindgen(method, catch)]
    fn write(this: &Storage, path: &str, at: f64, bytes: &[u8]) -> Result<(), JsValue>;
}

struct Worker(Storage);

// wasm in a browser runs on one thread: the storage is only ever called on the worker's.
unsafe impl Send for Worker {}
unsafe impl Sync for Worker {}

impl Host for Worker {
    fn size(&self, path: &str) -> Result<u64> {
        Ok(self.0.size(path).map_err(from_js)? as u64)
    }

    fn read(&self, path: &str, at: u64, bytes: &mut [u8]) -> Result<usize> {
        Ok(self.0.read(path, at as f64, bytes).map_err(from_js)? as usize)
    }

    fn write(&self, path: &str, at: u64, bytes: &[u8]) -> Result<()> {
        self.0.write(path, at as f64, bytes).map_err(from_js)
    }
}

/// The page records the input itself, its frames handed over by `record_side`: an AudioWorklet runs on a thread
/// of its own, which the worker's wasm cannot share.
struct NoInput;

impl Capture for NoInput {
    fn inputs(&self) -> Result<Vec<Input>> {
        Ok(Vec::new())
    }

    fn open(
        &self,
        _: Option<&str>,
        _: usize,
        _: Option<u32>,
        _: Producer<[f32; 2]>,
        _: Arc<AtomicBool>,
        _: Arc<Glitches>,
    ) -> Result<Opened> {
        bail!("the page records the input")
    }
}

/// A catalogue through the web app's server, which holds its keys: `/api/discogs/…`, `/api/musicbrainz/…` and
/// `/api/image?url=…` forward to it. A Web Worker may wait on a request, which a port asks for.
struct Server(Source);

impl Server {
    fn get(&self, path: &str, query: &[(&str, &str)], binary: bool) -> Result<JsValue> {
        let params = UrlSearchParams::new().map_err(from_js)?;
        for (key, value) in query {
            params.append(key, value);
        }
        let url = format!("/api/{path}?{}", String::from(params.to_string()));
        let request = XmlHttpRequest::new().map_err(from_js)?;
        request
            .open_with_async("GET", &url, false)
            .map_err(from_js)?;
        if binary {
            request.set_response_type(XmlHttpRequestResponseType::Arraybuffer);
        }
        request.send().map_err(from_js)?;
        let status = request.status().map_err(from_js)?;
        ensure!(status == 200, "{url}: HTTP {status}");
        request.response().map_err(from_js)
    }

    fn text(&self, path: &str, query: &[(&str, &str)]) -> Result<String> {
        (self.get(path, query, false)?.as_string()).ok_or_else(|| anyhow!("{path}: no text"))
    }
}

impl Catalog for Server {
    fn source(&self) -> Source {
        self.0
    }

    fn search(&self, criteria: &Criteria) -> Result<Vec<Candidate>> {
        match self.0 {
            Source::Discogs => {
                let query = catalog_discogs::search_query(criteria);
                let query: Vec<_> = query.iter().map(|(k, v)| (*k, v.as_str())).collect();
                catalog_discogs::candidates_from_json(
                    &self.text("discogs/database/search", &query)?,
                )
            }
            Source::MusicBrainz => {
                let query = catalog_musicbrainz::query(criteria);
                catalog_musicbrainz::candidates_from_json(
                    &self.text("musicbrainz/release", &[("query", &query)])?,
                )
            }
        }
    }

    fn release(&self, id: &str) -> Result<Release> {
        match self.0 {
            Source::Discogs => catalog_discogs::release_from_json(
                &self.text(&format!("discogs/releases/{id}"), &[])?,
            ),
            Source::MusicBrainz => catalog_musicbrainz::release_from_json(&self.text(
                &format!("musicbrainz/release/{id}"),
                &[("inc", catalog_musicbrainz::RELEASE_INC)],
            )?),
        }
    }

    fn image(&self, url: &str) -> Result<Vec<u8>> {
        Ok(Uint8Array::new(&self.get("image", &[("url", url)], true)?).to_vec())
    }
}
