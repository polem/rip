# Plan

A vinyl ripping app for iOS, macOS and Android around a shared Rust core: record each side, split it into
tracks, identify the release, process the sound lightly, analyse it, and export lossless files with complete
metadata.

## Architecture

Hexagonal: `core` holds the domain and the use cases over ports; adapters implement the ports; hosts wire them.

| Platform | UI | Link to the core | Audio | Encoders |
|---|---|---|---|---|
| iOS / macOS | SwiftUI | UniFFI (Swift) | cpal on the `AVAudioSession` route (`.measurement`) | AudioToolbox (FLAC, ALAC) |
| Android | Jetpack Compose | UniFFI (Kotlin) | cpal / AAudio | Rust (FLAC, ALAC) |

- `core` — albums, sides, tracks, silence splitting, the recording use case; ports `Capture` and `Store`.
- `adapters/capture-cpal` — `Capture` on the system's inputs, at the rate chosen in Settings (48 kHz by default, or
  the device's best ≤ 96 kHz), else the nearest the device has, never resampled.
  `Playback` on its output, at the take's rate when the device plays it, else converted linearly for listening.
- `adapters/files` — `Store`: `album.json`, 24-bit FLAC takes flushed every second (WAV before #82, still read), their levels, FLAC export.
- `hosts/ffi` — the ripper through UniFFI.
- `ios`, `android` — thin apps.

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
- **While recording**, the side is split anew every 5 s of it, after the tracklist the album has by then (the
  release's, else the photos'), and its tracks named by position; each track over is analysed in the background,
  read back from the take as it is flushed. Stopping splits the whole take the same way and keeps the analyses of the
  tracks whose bounds did not move.
  Releases have any number of sides (A, B, C, D…).
- **End of a side**: a locked groove (the same crackle and groove noise every turn, 1.8 s at 33, 1.33 s at 45,
  quiet in between; a scratch between songs clicks every turn too, but its noise differs)
  is found from the levels on every platform: after four turns it stops the recording and is lead-out, never part
  of the last track. On iOS and macOS, SoundAnalysis' built-in classifier (3 s windows a second apart) gives a
  probability of music per second, kept with the side: it ends the recording on 20 s without music, twice the
  longest gap measured between songs, and only when the level above 150 Hz stayed under −50 dBFS for them too (a
  crackle under a second ignored): a beat the classifier misses keeps the recording on. It also vetoes gaps of 3 s
  or more still heard as music.
  Android keeps the level rules; YAMNet on TFLite would be its equivalent.
- **Auto-start**: an armed recording opens the input and writes nothing; the last 10 s stay in memory. When its level
  above 150 Hz (no hum, thump nor rumble) stays 12 dB over the surface noise heard for two seconds, a pop ignored, or
  the classifier gives music 0.6 or more for two (an idle input's hum gets 0.5), the take starts with them at its
  head: with the end-of-side rules, a side records hands-free. The classifier ends a side on silence only after it
  was that sure of its music: a beat-only intro stays below 0.44.
- **Diagnostics**: each recording keeps `side-x.log.json` beside its take, a line a second since the input opened:
  level, surface noise while armed, probability of music, state, and what was decided and why.
- **Capture level**: the record screen marks the target zone on its meters (music peaking around −12 dBFS, between
  −18 and −6) and judges the last 10 s of sound: too hot over −3 dBFS (a click could clip), very low under −30 while
  recording. Before an album's first side, a dismissible turntable checklist: record, stylus, tracking force and
  anti-skate, speed, input level.
- **Sound**: declick, rumble high-pass (~20 Hz), DC removal, one normalising gain per album (its loudest
  peak to −1 dBFS, measured over every track through the chain but its repairs, both channels linked: a tenth of
  the chain's cost, the same peak unless a click louder than the music outlasts them, which leaves the album quieter), then a "colour"
  preset (Neutral, Warm, Bright, Club) with an intensity, per album or per track; without normalising, a ceiling
  turns true peaks over −1 dBTP down from 2 ms ahead and leaves a track never over it untouched. One Rust chain for
  preview and export; the raw take is kept.
- **Player** in the app: before/after comparison, playback around each cut.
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
- **Analysis**: BPM and key, from dj's `core/library`; tags `BPM`, `INITIALKEY` (`Am`).
- **Speed** is reported, never corrected: tuning offset from A440 and tempi across the record, Discogs durations
  when known; warning above 0.5 % and for 33/45 (×1.35), per side with a confidence. Not genre-specific.
- **Export**: FLAC or ALAC, 24-bit at the capture rate, through an `Encoder` port (AudioToolbox on Apple
  systems, Rust on Android); tags and cover written by one Rust tagger. ReplayGain 2 track and album gain and peak
  (BS.1770 loudness, −18 LUFS reference) from the measuring pass, scaled by the gain applied. Each track is then
  processed once, a block at a time as it is encoded, never held whole; per-track progress and ETA.
- **Tags**: artist, album artist, album, title, year, label, catalogue number, barcode, `MEDIA=Vinyl`,
  disc number and total, position (`A1`), MusicBrainz and Discogs ids, BPM, key, colour, embedded cover (Discogs
  image, else the user's photo).
- **Folders**: `Album Artist/Album (Year)/A1 - Title.flac`, no disc folder.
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
