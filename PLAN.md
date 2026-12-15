# Plan

A vinyl ripping app for iOS, macOS, Android, the desktop and the web around a shared Rust core: record each side,
split it into tracks, identify the release, process the sound lightly, analyse it, and export lossless files with
complete metadata.

## Architecture

Hexagonal: `core` holds the domain and the use cases over ports; adapters implement the ports; hosts wire them.

| Platform | UI | Link to the core | Audio | Encoders |
|---|---|---|---|---|
| iOS / macOS | SwiftUI | UniFFI (Swift) | cpal on the `AVAudioSession` route (`.measurement`) | AudioToolbox (FLAC, ALAC) |
| Android | Jetpack Compose | UniFFI (Kotlin) | cpal / AAudio | Rust (FLAC, ALAC) |
| Web | React (TanStack Start) | wasm-bindgen, in a Web Worker | `getUserMedia` raw (no voice processing), AudioWorklet | Rust (FLAC, ALAC) |
| Desktop (macOS, Windows, Linux) | gpui | Rust, directly | cpal | Rust (FLAC, ALAC) |

- `core` — albums, sides, tracks, silence splitting, the recording use case, speed checks, the sound chain, export
  naming and tags; ports (`ports.rs`): `Capture`, `Playback`, `Store` (with `TakeWriter`; takes read by range:
  `take_frames`, `read(start, frames, chunk)`; `export` streams a track through its chain, tagged), `Encoder`
  (`encode(format, rate, Pcm, count, Tag, Output)`: frames pulled as needed, written to a seekable output, tagged
  through a closure over the encoded bytes), `Catalog`, `Collection`, `Fingerprints`.
- `analysis` — tempo and beat grid, key and tuning from a track's frames as they stream, ported from crabsoup
  (libKeyFinder's method for the key).
- `adapters/capture-cpal` — `Capture` on the system's inputs, at the rate chosen in Settings (48 kHz by default, or
  the device's best ≤ 96 kHz), else the nearest the device has, never resampled.
  `Playback` on its output, at the take's rate when the device plays it, else converted linearly for listening.
- `adapters/files` — `Store`: `album.json`, 24-bit FLAC takes flushed every second (WAV before #82, still read), their
  levels, FLAC or ALAC export, one tagger for both; `Files` on disk, `Memory` over a browser's storage; audio files
  imported as sides (WAV, AIFF, FLAC, ALAC, MP3, AAC).
- `adapters/encode-rust` — `Encoder` in Rust (FLAC, ALAC); `adapters/discogs` — `Catalog`, `Collection`;
  `adapters/musicbrainz` — `Catalog`; `adapters/acoustid` — `Fingerprints`.
- `hosts/ffi` — the ripper through UniFFI; `NativeEncoder` lets the Apple apps encode through AudioToolbox, each track
  handed over as a temporary WAV.
- `hosts/wasm` — the ripper for a Web Worker, its store `Memory` over the worker's storage, its catalogues through
  the web app's server; no threads, so the core's parallel work runs in sequence.
- `hosts/desktop` — the ripper in gpui for macOS, Windows and Linux, on `~/Music/Rip` as the Mac app: albums,
  recording with meters, tracks, export; packaged by cargo-packager (`.github/workflows/installers.yml`: dmg, NSIS,
  deb, AppImage).
- `ios`, `android`, `web` — thin apps.
- **Web**: the library lives in a folder picked with `showDirectoryPicker` (Chrome, Edge), laid out as the native
  apps lay it, so picking the Mac app's Music › Rip shares its library; elsewhere, or until one is picked, in OPFS.
  The worker reads each file through a snapshot sliced by `FileReaderSync`, never whole; files the core writes as it
  goes (a take, an export's tracks) are OPFS sync access handles. IndexedDB keeps the settings, the picked folder,
  the Discogs collection's cache and an index of the albums. Discogs, MusicBrainz and cover images go through the
  app's server, which holds the keys. A recording streams its frames to the worker into OPFS, stops on the core's
  `SilenceStop`, and is split once stopped. An export encodes each track into OPFS, then streams it into a zip saved
  where the user picks, a picked folder, or a zip downloaded from the worker's storage.

## Decisions

- **Identification** at any time (before, during or after recording), automatic methods first, no fixed order:
  - photos of sleeve and labels: on-device text and barcode reading (Vision, ML Kit), lines sent to Rust with their
    height, which fills the album (the biggest lines as artist and title, label, catalogue number, year, barcode, a
    back sleeve's tracklist) and searches the catalogues switched on in Settings; the user picks a candidate, whose
    values replace what photos read but never what the user typed, and can undo it;
  - each photo taken or picked is confirmed in a sheet: what it shows (front, back, label of side A…Z, run-out),
    the guess preselected; before a side is recorded, its label is asked for unless the tracklist places tracks on
    it, kept as that side's label and read at once for the live naming;
  - positions often missing: a label's title lines are its side's tracks (credits, codes, ℗/©, speed, label name and
    artist dropped; a version alone under a title is that title's version as a track of its own), markers (Side Two,
    Face B, Seite 2, Lado B, AA, B-Side) start another side; a label's titles another side lists are that side's, and
    a side's unmarked label listing more than the side holds leaves the rest to the next sides while none lists its
    own; titles without a side are dealt to the recorded sides by printed durations (the partition best matching each
    side's music), else by track counts;
  - while typing a detail, suggestions from the photos' lines and the active catalogues;
  - audio: Chromaprint fingerprint in Rust, looked up on AcoustID → MusicBrainz;
  - Shazam (ShazamKit, iOS and Android) as an optional adapter, once there is an Apple Developer account.
- **Accounts**: Discogs through OAuth 1.0a (app registered on Discogs, `rip://discogs` callback); AcoustID user
  key pasted; MusicBrainz login in the browser. Stored in the Keychain / Keystore. MusicBrainz User-Agent
  contact is a project URL.
- **Contributions**, each confirmed by the user: fingerprints submitted to AcoustID for identified recordings; a
  release missing from MusicBrainz seeded into its release editor (Discogs data, measured durations, positions).
- **Splitting** at the side's gaps, measured above 150 Hz where they sit at the groove noise (rumble fills them
  20 dB higher): a gap is a second or more at that noise, crackles under 3 s within it, and not heard as music. The
  release's tracklist, when known, gives the track count and its lengths tell which gap ends each track, however far
  off the sleeve is; songs blended into each other are cut at their quietest moment only once both are heard. Each
  track starts 0.15 s before its first sound and ends 0.5 s after its fade reaches the groove noise.
- **While recording** (native apps; the web splits once stopped), the side is split anew every 5 s of it, after the
  tracklist the album has by then (the release's, else the photos'), and its tracks named by position; each track
  over is analysed in the background, read back from the take as it is flushed. Stopping
  splits the whole take the same way and keeps the analyses of the tracks whose bounds did not move.
  Releases have any number of sides (A, B, C, D…).
- **End of a side**: a locked groove (the same crackle and groove noise every turn, 1.8 s at 33, 1.33 s at 45,
  quiet in between; a scratch between songs clicks every turn too, but its noise differs)
  is found from the levels on the native apps: after four turns it stops the recording and is lead-out, never part
  of the last track. On iOS and macOS, SoundAnalysis' built-in classifier (3 s windows a second apart) gives a
  probability of music per second, kept with the side: it ends the recording once nine in ten of the last N seconds
  are under 0.4 (N set in Settings, 20 s by default, twice the longest gap measured between songs; 0 turns this stop
  off, a locked groove still ends it), and only when the level above 150 Hz stayed under −50 dBFS for them too (a
  crackle under a second ignored): a beat the classifier misses keeps the recording on. It also vetoes gaps
  of 3 s or more still heard as music.
  Without the classifier, or when it lags more than 10 s, the levels alone end it (under −50 dBFS for N s after
  music): Android, and the web through the same rule in core (`SilenceStop`). YAMNet on TFLite would be Android's
  classifier.
- **Auto-start** (native apps): an armed recording opens the input and writes nothing; the last 10 s stay in memory.
  The take starts, with them at its head, when the level over the full band (a beat-only intro's kick is below
  150 Hz), the median of the last five levels so a pop is ignored, stays 12 dB over the floor (the level nine in ten
  of the last 10 s exceed) for 1 s; or when the classifier gives music 0.6 or more for two seconds (an idle input's
  hum gets about 0.5); or at once when the floor was already at −50 dBFS or more after 2 s armed, the needle playing.
  With the end-of-side rules, a side records hands-free. The classifier ends a side on silence only after it was that
  sure of its music: a beat-only intro (0.1 to 0.4) never ends a side not yet begun.
- **Diagnostics**: each recording keeps `side-x.log.json` beside its take, a line a second since the input opened:
  level, floor while armed, probability of music, whether armed, and what was decided and why. A recording stopped
  before the record started made no side: its log is kept as `armed-<unix ms>.log.json` in the album's folder.
- **Capture level**: the record screen marks the target zone on its meters (music peaking around −12 dBFS, between
  −18 and −6) and judges the last 10 s of sound: too hot over −3 dBFS (a click could clip), very low under −30 while
  recording. Before an album's first side, a dismissible turntable checklist: record, stylus, tracking force and
  anti-skate, speed, input level.
- **Sound**, in this order: DC removal (5 Hz) and rumble high-pass (20–30 Hz), mono bass (left and right summed below
  80–150 Hz), declick and decrackle (each with a sensitivity), de-essing (off by default), a "colour" preset (Neutral,
  Warm, Bright, Club, Punch, Wide) with an intensity, then one normalising gain per album (its loudest peak to
  −1 dBFS, measured over every normalised track through the chain but its repairs, both channels linked: a tenth of the
  chain's cost, the same peak unless a click louder than the music outlasts them, which leaves the album quieter);
  without normalising, a ceiling turns true peaks over −1 dBTP down from 2 ms ahead and leaves a track never over it
  untouched. Settings per album or per track. One Rust chain for preview and export; the raw take is kept.
- **Player** in the app: before/after comparison, playback around each cut, and a side's removed clicks alone
  (what declick takes out of its chain, declick on or off) to tune its sensitivity by ear: playback only, never
  exported.
- **Recording across the app**: a side records or waits for the record whatever screen is shown, a red banner
  leading back to it; only Stop ends it, leaving closes an input opened only to listen. On iOS the session is
  `.playAndRecord`, `.measurement`, with A2DP and mixed with others while the input is open: music plays on AirPods
  as the interface records (the AirPods' microphone is never the input, the interface is asserted again on route
  changes), at the rate the route allows. Interruptions and route changes are noted in the take's log; the capture
  resumes once the session is active again.
- **Music player**: the exported files, read from their tags wherever they were exported (AVFoundation; MediaStore
  or the chosen tree with `MediaMetadataRetriever`), in a Library tab beside Records: albums, search, Now Playing, Play next and Add to queue,
  a mini player on every screen. `AVQueuePlayer` with the lock screen's and AirPods' controls; Media3 ExoPlayer in a
  `MediaSessionService` on Android. While recording, iOS' mixable session keeps Rip off the lock screen's Now
  Playing.
- **Analysis**: BPM and beat grid, key and tuning, by the `analysis` crate; tags `BPM`, `INITIALKEY` (`Am`).
- **Speed** is reported, never corrected: tuning offset from A440, release durations when known, tempi vouching for
  the ratio, per side with a confidence. Warns (`SpeedCheck::warning`, in core) when played at the wrong RPM (33/45,
  ×1.35, from durations) or when the side lasts over 20 % longer or shorter than the release says. Not
  genre-specific.
- **Export**: FLAC or ALAC, 24-bit at the capture rate, through an `Encoder` port (AudioToolbox on Apple
  systems, Rust on Android and the web); tags and cover written by one Rust tagger. ReplayGain 2 track and album gain and peak
  (BS.1770 loudness, −18 LUFS reference) from the measuring pass, scaled by the gain applied. Each track is then
  processed once, a block at a time as it is encoded, never held whole; per-track progress and ETA.
- **Tags**, empty ones left out: `ARTIST` (the track's, else the album's), `ALBUMARTIST`, `ALBUM`, `TITLE`,
  `TRACKNUMBER` and `TRACKTOTAL` (across the record, or within its disc when there are several, as Picard does),
  `DISCNUMBER` and `DISCTOTAL` (several discs only), `DATE`, `LABEL`, `CATALOGNUMBER`, `BARCODE`, `RELEASECOUNTRY`,
  `MEDIA=Vinyl`, `MUSICBRAINZ_ALBUMID`, `MUSICBRAINZ_TRACKID`, `DISCOGS_RELEASE_ID`, `VINYLTRACK` (the position:
  `A1`, or `A` for a side's only track), `BPM`, `INITIALKEY`, `REMIXER`, `PRODUCER` (the track's, else the album's),
  `COPYRIGHT`, ReplayGain; embedded front cover (the catalogue's image, Discogs or Cover Art Archive, else the user's
  photo). Vorbis comments in FLAC; in ALAC the standard atoms, else Picard's freeform names. Not done: a colour tag.
- **Folders**: `Album Artist/Album (Year)/A1 - Title.flac` (`.m4a` for ALAC), no disc folder; a side's only track is
  `A - Title`; no year drops `(Year)`; missing names become `Unknown Artist`, `Unknown Album`, `Track N`.
- **Minimum versions**: iOS 18, macOS 15, Android 10 (API 29).

## Steps

1. **Foundations** — record, split at silences, name by hand, export FLAC, on iOS and Android.
2. **Identification** — photos, Discogs (OAuth) and MusicBrainz, AcoustID; multi-side releases, automatic naming,
   complete tags, cover.
3. **Sound** — player, processing chain, colours, before/after.
4. **Analysis** — BPM, key, speed warnings.
5. **Encoders** — ALAC, native Apple encoders.
6. **Contributions and Shazam**.

## Open risks

- cpal's AAudio backend sets no input preset: Android's default (`VOICE_RECOGNITION`) may process the signal on
  some devices.
- Underground releases often lack durations on Discogs: speed checks then rest on tuning and tempo alone.
