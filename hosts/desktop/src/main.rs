#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Display;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use capture_cpal::Cpal;
use catalog_discogs::Discogs;
use catalog_musicbrainz::MusicBrainz;
use fingerprints_acoustid::AcoustId;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Div, ElementId, FontWeight, Hsla, MouseButton,
    MouseDownEvent, ObjectFit, Pixels, SharedString, Stateful, Window, WindowBounds, WindowOptions,
    anchored, canvas, deferred, div, img, prelude::*, px, relative, rgb, size,
};
use gpui_platform::application;
use rip_core::album::side_name;
use rip_core::ports::{Catalog, Fingerprints, Input};
use rip_core::{Album, ExportProgress, ExportState, Format, LevelAdvice, Ripper, Status, Track};
use store_files::Files;

mod icons;
mod player;
mod theme;

use icons::icon;
use player::{Player, Repeat};
use theme::{TOOLBAR_HEIGHT, Theme};

const STRIP_BUCKETS: usize = 160;
const LIVE_BUCKETS: usize = 300;

/// The window's page, as the Mac app's sidebar section and navigation stack.
#[derive(Clone, PartialEq)]
enum Page {
    Records,
    Album(String),
    /// The record page of an album, or the Recording section with nothing recording.
    Record(Option<String>),
}

enum Phase {
    Idle,
    Recording {
        album: String,
        status: Status,
    },
    Splitting {
        album: String,
    },
    Exporting {
        album: String,
        progress: Option<ExportProgress>,
    },
}

struct Rip {
    ripper: Arc<Ripper>,
    /// Where each album's folder is, its cover in it.
    takes: PathBuf,
    albums: Vec<Album>,
    page: Page,
    inputs: Vec<Input>,
    /// The chosen input's id; the system's default when none.
    input: Option<String>,
    /// The input picker's menu is open.
    picking: bool,
    phase: Phase,
    message: Option<SharedString>,
    player: Player,
    /// A poll is running, for the phase or the player.
    watching: bool,
    /// The player's display shows the time when hovered, as the Mac app's.
    player_hovered: bool,
    /// The player's Playing Next list is open.
    queue_open: bool,
    /// Where the progress bar was drawn, to seek where it is clicked.
    progress: Rc<Cell<Bounds<Pixels>>>,
    /// Each side's levels in buckets, for its strip: by album and side.
    strips: HashMap<(String, usize), Vec<f32>>,
    /// The take in progress' levels, drawn again every second.
    live: Vec<f32>,
    /// The checklist before an album's first side, dismissed.
    checklist_hidden: bool,
    polls: u32,
}

/// GitHub Actions passes an unset secret as an empty string.
fn key(value: Option<&'static str>) -> Option<&'static str> {
    value.filter(|k| !k.is_empty())
}

/// On the Mac app's library, `~/Music/Rip`, so both apps share it; with the takes' folder.
fn ripper() -> Result<(Ripper, PathBuf)> {
    let library = dirs::audio_dir().context("no music folder")?.join("Rip");
    let (takes, music) = (library.join("Takes"), library.join("Music"));
    let discogs = Arc::new(
        match (
            key(option_env!("DISCOGS_CONSUMER_KEY")),
            key(option_env!("DISCOGS_CONSUMER_SECRET")),
        ) {
            (Some(key), Some(secret)) => Discogs::with_consumer(key, secret),
            _ => Discogs::anonymous(),
        },
    );
    let catalogs: Vec<Arc<dyn Catalog>> = vec![discogs.clone(), Arc::new(MusicBrainz::new())];
    let fingerprints = key(option_env!("ACOUSTID_CLIENT"))
        .map(|key| Arc::new(AcoustId::new(key.to_string())) as Arc<dyn Fingerprints>);
    let store = Files::new(
        takes.to_string_lossy().into_owned(),
        music.to_string_lossy().into_owned(),
    );
    let ripper = Ripper::new(Arc::new(Cpal), Arc::new(store), catalogs, fingerprints)?
        .with_playback(Arc::new(Cpal))
        .with_collection(discogs);
    Ok((ripper, takes))
}

impl Rip {
    fn new(ripper: Ripper, takes: PathBuf) -> Self {
        let ripper = Arc::new(ripper);
        let mut rip = Self {
            player: Player::new(ripper.clone()),
            watching: false,
            player_hovered: false,
            queue_open: false,
            progress: Rc::default(),
            strips: HashMap::new(),
            live: Vec::new(),
            checklist_hidden: false,
            polls: 0,
            ripper,
            takes,
            albums: Vec::new(),
            page: Page::Records,
            inputs: Vec::new(),
            input: None,
            picking: false,
            phase: Phase::Idle,
            message: None,
        };
        rip.reload_inputs();
        rip.reload();
        rip
    }

    fn say(&mut self, e: impl Display) {
        self.message = Some(e.to_string().into());
    }

    fn reload(&mut self) {
        match self.ripper.albums() {
            Ok(albums) => self.albums = albums,
            Err(e) => self.say(e),
        }
    }

    /// An interface may have been plugged in since.
    fn reload_inputs(&mut self) {
        match self.ripper.inputs() {
            Ok(inputs) => {
                if self
                    .input
                    .as_ref()
                    .is_some_and(|id| !inputs.iter().any(|i| &i.id == id))
                {
                    self.input = None;
                }
                self.inputs = inputs;
            }
            Err(e) => self.say(e),
        }
    }

    fn album(&self, id: &str) -> Option<&Album> {
        self.albums.iter().find(|a| a.id == id)
    }

    /// Records copied from another device come without their takes: those sides show, but nothing plays or exports.
    fn has_take(&self, album: &Album, side: &rip_core::Side) -> bool {
        self.takes.join(&album.id).join(&side.file).exists()
    }

    fn cover(&self, album: &Album) -> Option<PathBuf> {
        album
            .cover
            .as_ref()
            .map(|cover| self.takes.join(&album.id).join(cover))
    }

    /// The album being recorded or split, which keeps others from recording.
    fn taking(&self) -> Option<&str> {
        match &self.phase {
            Phase::Recording { album, .. } | Phase::Splitting { album } => Some(album),
            _ => None,
        }
    }

    fn exporting(&self, id: &str) -> Option<&Option<ExportProgress>> {
        match &self.phase {
            Phase::Exporting { album, progress } if album == id => Some(progress),
            _ => None,
        }
    }

    fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        if let Page::Album(id) = &page {
            self.load_strips(&id.clone());
        }
        self.page = page;
        self.message = None;
        self.picking = false;
        cx.notify();
    }

    /// Reads the strips of the album's sides not read yet: their levels outlive their takes.
    fn load_strips(&mut self, id: &str) {
        let Some(album) = self.album(id) else {
            return;
        };
        let missing: Vec<(usize, u64)> = album
            .sides
            .iter()
            .enumerate()
            .filter(|(s, _)| !self.strips.contains_key(&(id.to_string(), *s)))
            .map(|(s, side)| (s, side.frames))
            .collect();
        for (s, frames) in missing {
            let peaks = self
                .ripper
                .overview(id, s, 0, frames, STRIP_BUCKETS)
                .unwrap_or_default();
            self.strips.insert((id.to_string(), s), peaks);
        }
    }

    /// Follows the recording, the export and the player until all are done.
    fn watch(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.watching, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let busy = this.update(cx, |rip, cx| {
                    rip.watching = rip.poll(cx);
                    rip.watching
                });
                if !matches!(busy, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    fn poll(&mut self, cx: &mut Context<Self>) -> bool {
        let playing = self.player.tick().unwrap_or_else(|e| {
            self.say(e);
            false
        });
        cx.notify();
        self.poll_phase(cx) || playing
    }

    fn poll_phase(&mut self, cx: &mut Context<Self>) -> bool {
        match &mut self.phase {
            Phase::Recording { album, status } => {
                *status = self.ripper.status();
                if !status.recording {
                    self.stop(cx);
                    return true;
                }
                self.polls += 1;
                if self.polls % 10 == 1 && !status.armed {
                    let side = self
                        .albums
                        .iter()
                        .find(|a| &a.id == album)
                        .map_or(0, |a| a.sides.len());
                    if let Ok(peaks) =
                        self.ripper
                            .overview(album, side, 0, status.frames, LIVE_BUCKETS)
                    {
                        self.live = peaks;
                    }
                }
            }
            Phase::Exporting { album, progress } => {
                *progress = self.ripper.export_progress(album);
            }
            Phase::Idle | Phase::Splitting { .. } => return false,
        }
        true
    }

    /// Runs a player action, then follows what it plays.
    fn play_with(
        &mut self,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Player) -> Result<()>,
    ) {
        if let Err(e) = action(&mut self.player) {
            self.say(e);
        }
        self.watch(cx);
        cx.notify();
    }

    fn play_album(&mut self, id: &str, start: usize, cx: &mut Context<Self>) {
        let Some(album) = self.album(id) else {
            return;
        };
        let takes: Vec<bool> = album
            .sides
            .iter()
            .map(|side| self.has_take(album, side))
            .collect();
        let songs = player::songs(album, self.cover(album), &takes);
        self.play_with(cx, |player| player.play(songs, start));
    }

    fn new_record(&mut self, cx: &mut Context<Self>) {
        match self.ripper.create_album() {
            Ok(album) => {
                self.reload();
                self.show(Page::Album(album.id), cx);
            }
            Err(e) => self.say(e),
        }
    }

    fn record(&mut self, album: String, cx: &mut Context<Self>) {
        self.message = None;
        if let Err(e) = self.player.stop() {
            self.say(e);
        }
        self.reload_inputs();
        match self.ripper.start(&album, self.input.as_deref(), 0) {
            Ok(()) => {
                self.live.clear();
                self.polls = 0;
                self.phase = Phase::Recording {
                    status: self.ripper.status(),
                    album,
                };
                self.watch(cx);
            }
            Err(e) => self.say(e),
        }
        cx.notify();
    }

    /// Splitting the side runs off the main thread; then back to the record, as the Mac app goes.
    fn stop(&mut self, cx: &mut Context<Self>) {
        let Phase::Recording { album, .. } = &self.phase else {
            return;
        };
        let album = album.clone();
        self.phase = Phase::Splitting {
            album: album.clone(),
        };
        let ripper = self.ripper.clone();
        cx.spawn(async move |this, cx| {
            let stopped = cx
                .background_executor()
                .spawn(async move { ripper.stop() })
                .await;
            this.update(cx, |rip, cx| {
                rip.phase = Phase::Idle;
                rip.reload();
                rip.load_strips(&album);
                if rip.page == Page::Record(Some(album.clone())) {
                    rip.show(Page::Album(album), cx);
                }
                if let Err(e) = stopped {
                    rip.say(e);
                }
                cx.notify();
            })
        })
        .detach();
        cx.notify();
    }

    fn export(&mut self, album: String, cx: &mut Context<Self>) {
        self.message = None;
        self.phase = Phase::Exporting {
            album: album.clone(),
            progress: None,
        };
        self.watch(cx);
        let ripper = self.ripper.clone();
        cx.spawn(async move |this, cx| {
            let exported = cx
                .background_executor()
                .spawn(async move { ripper.export(&album) })
                .await;
            this.update(cx, |rip, cx| {
                rip.phase = Phase::Idle;
                if let Err(e) = exported {
                    rip.say(e);
                }
                rip.reload();
                cx.notify();
            })
        })
        .detach();
        cx.notify();
    }
}

fn untitled(title: &str) -> String {
    if title.is_empty() { "Untitled" } else { title }.to_string()
}

fn unknown_artist(artist: &str) -> String {
    if artist.is_empty() {
        "Unknown artist"
    } else {
        artist
    }
    .to_string()
}

fn minutes(seconds: f64) -> String {
    let seconds = seconds.max(0.).round() as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn duration(frames: u64, rate: u32) -> String {
    minutes(frames as f64 / f64::from(rate.max(1)))
}

/// `.borderedProminent` for the primary action, `.bordered` for the others; clickable only when `enabled`.
fn button(
    t: &Theme,
    id: impl Into<ElementId>,
    glyph: Option<&str>,
    label: impl Into<SharedString>,
    prominent: bool,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let colour = match (prominent, enabled) {
        (_, false) => t.tertiary,
        (true, true) => gpui::white(),
        (false, true) => t.accent,
    };
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(32.))
        .px(px(16.))
        .rounded(t.control_radius)
        .whitespace_nowrap()
        .text_color(colour)
        .when(prominent, |b| b.font_weight(FontWeight::SEMIBOLD))
        .bg(if prominent && enabled {
            t.accent
        } else {
            t.fill
        })
        .when(enabled, |b| {
            b.cursor_pointer()
                .map(|b| {
                    if prominent {
                        let (hover, pressed) = (t.accent_hover, t.accent_hover.opacity(0.85));
                        b.hover(move |s| s.bg(hover)).active(move |s| s.bg(pressed))
                    } else {
                        let (hover, pressed) = (t.selection, t.pressed);
                        b.hover(move |s| s.bg(hover)).active(move |s| s.bg(pressed))
                    }
                })
                .on_click(on_click)
        })
        .children(glyph.map(|g| icon(g, 14., colour)))
        .child(label.into())
}

/// A toolbar's borderless button: an icon on a square that shades when hovered and pressed.
fn tool(
    t: &Theme,
    id: impl Into<ElementId>,
    glyph: &str,
    size: f32,
    colour: Hsla,
    side: f32,
) -> Stateful<Div> {
    let (hover, pressed) = (t.hover, t.pressed);
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(side))
        .rounded(px(if side > 30. { 8. } else { 6. }))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
        .child(icon(glyph, size, colour))
}

/// The album's cover, else `Cover`'s placeholder: `glyph` on the fill.
fn cover(t: &Theme, path: Option<PathBuf>, side: f32, radius: f32, glyph: &str) -> AnyElement {
    // On the content's opaque colour: a translucent fill would let a shadow under it show through.
    let frame = div()
        .size(px(side))
        .flex_none()
        .rounded(px(radius))
        .overflow_hidden()
        .bg(t.content);
    match path {
        Some(path) => frame
            .child(img(path).size_full().object_fit(ObjectFit::Cover))
            .into_any_element(),
        None => frame
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(t.fill)
                    .child(icon(glyph, (side * 0.4).min(64.), t.secondary.opacity(0.6))),
            )
            .into_any_element(),
    }
}

/// `SongRow`: a 64-pt row with artwork, title over subtitle and what trails them; its separator under the text.
fn song_row(
    t: &Theme,
    art: AnyElement,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    trailing: Option<AnyElement>,
    divider: bool,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .h(px(64.))
        .child(art)
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .self_stretch()
                .items_center()
                .gap_3()
                .when(divider, |d| d.border_b_1().border_color(t.separator))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title.into()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(t.small)
                                .text_color(t.secondary)
                                .child(subtitle.into()),
                        ),
                )
                .children(trailing),
        )
}

/// `Tempo`'s key, on the Camelot wheel's colour.
fn key_chip(t: &Theme, key: &str) -> Div {
    div()
        .px(px(6.))
        .py(px(2.))
        .rounded(px(6.))
        .bg(rgb(theme::camelot(key)))
        .text_color(rgb(0x1C1C1E))
        .text_size(t.small)
        .font_weight(FontWeight::BOLD)
        .child(key.to_string())
}

/// `Tempo`: a track's tempo and its key.
fn tempo(t: &Theme, track: &Track) -> Option<AnyElement> {
    let key = track.key.as_deref().filter(|k| !k.is_empty());
    if track.bpm.is_none() && key.is_none() {
        return None;
    }
    Some(
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(t.small)
            .text_color(t.secondary)
            .whitespace_nowrap()
            .children(track.bpm.map(|bpm| format!("{} BPM", bpm.round())))
            .children(key.map(|key| key_chip(t, key)))
            .into_any_element(),
    )
}

/// A grouped form's section: its rows on the group's fill, its footer under it.
fn group(t: &Theme, body: Div, footer: Option<&str>) -> Div {
    div()
        .flex()
        .flex_col()
        .child(
            body.rounded(t.group_radius)
                .bg(t.group)
                .border_1()
                .border_color(t.separator),
        )
        .children(footer.map(|footer| {
            div()
                .pt(px(6.))
                .px_3()
                .text_size(t.small)
                .line_height(px(14.))
                .text_color(t.secondary)
                .child(footer.to_string())
        }))
}

/// A form row: at least 36 pt, 12 pt in.
fn form_row() -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .min_h(px(36.))
        .px_3()
}

fn section_title(text: impl Into<SharedString>, size: f32) -> Div {
    div()
        .px_3()
        .pb(px(if size > 14. { 8. } else { 6. }))
        .text_size(px(size))
        .font_weight(if size > 14. {
            FontWeight::BOLD
        } else {
            FontWeight::SEMIBOLD
        })
        .child(text.into())
}

/// From −60 to 0 dB, the target zone from −18 to −6 marked.
fn meter(t: &Theme, channel: &'static str, db: Option<f32>) -> AnyElement {
    let x = |db: f32| ((db + 60.) / 60.).clamp(0., 1.);
    let level = db.unwrap_or(-90.);
    let colour: Hsla = if level > -3. {
        t.red
    } else if level > -6. {
        t.yellow
    } else {
        rgb(0x28CD41).into()
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_size(t.small)
        .child(
            div()
                .w(px(12.))
                .font_weight(FontWeight::BOLD)
                .text_color(t.secondary)
                .child(channel),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .h(px(6.))
                .rounded(px(3.))
                .overflow_hidden()
                .bg(t.separator)
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .h_full()
                        .left(relative(x(-18.)))
                        .w(relative(x(-6.) - x(-18.)))
                        .bg(gpui::Hsla::from(rgb(0x28CD41)).opacity(0.25)),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .h_full()
                        .rounded(px(3.))
                        .w(relative(x(level)))
                        .bg(colour),
                ),
        )
        .child(
            div()
                .w(px(28.))
                .flex()
                .justify_end()
                .text_color(t.secondary)
                .child(if level <= -90. {
                    "−∞".to_string()
                } else {
                    format!("{level:.0}")
                }),
        )
        .into_any_element()
}

/// SwiftUI's `Label`: an icon, then its text.
fn labelled(glyph: &str, text: impl Into<SharedString>, colour: Hsla) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_color(colour)
        .child(icon(glyph, 14., colour))
        .child(text.into())
}

fn progress_bar(t: &Theme, progress: Option<&ExportProgress>, width: f32) -> AnyElement {
    let done = progress.map_or(0., |p| {
        p.tracks.iter().sum::<f32>() / p.tracks.len().max(1) as f32
    });
    div()
        .w(px(width))
        .h(px(5.))
        .rounded(px(3.))
        .bg(t.separator)
        .child(
            div()
                .h_full()
                .rounded(px(3.))
                .w(relative(done))
                .bg(t.accent),
        )
        .into_any_element()
}

/// `Waveform`: levels as bars, a pink mark at each cut, the part played tinted.
fn strip(t: &Theme, peaks: &[f32], cuts: &[f32], played: Option<(f32, f32)>, tall: f32) -> Div {
    let count = peaks.len().max(1) as f32;
    div()
        .relative()
        .flex()
        .items_center()
        .gap(px(1.))
        .h(px(64.))
        .children(peaks.iter().enumerate().map(|(i, peak)| {
            let at = i as f32 / count;
            let tinted = played.is_some_and(|(from, to)| at >= from && at < to);
            div()
                .flex_1()
                .h(px((peak * tall).max(2.)))
                .rounded(px(1.))
                .bg(if tinted {
                    t.accent.opacity(0.75)
                } else {
                    t.text.opacity(0.55)
                })
        }))
        .children(cuts.iter().map(|cut| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(*cut))
                .w(px(2.))
                .bg(t.accent)
        }))
}

/// `ContentUnavailableView`.
fn unavailable(t: &Theme, glyph: &str, title: &str, description: Option<&str>) -> AnyElement {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .pb(px(60.))
        .child(icon(glyph, 44., t.tertiary))
        .child(
            div()
                .mt_1()
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_string()),
        )
        .children(description.map(|d| div().text_color(t.secondary).child(d.to_string())))
        .into_any_element()
}

impl Rip {
    fn sidebar(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let recording = matches!(self.phase, Phase::Recording { .. });
        let item = |id: &'static str, glyph: &'static str, label: &'static str, selected: bool| {
            let hover = t.hover;
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_2()
                .h(px(28.))
                .px_2()
                .rounded(px(6.))
                .cursor_pointer()
                .when(selected, |d| d.bg(t.selection))
                .when(!selected, |d| d.hover(move |s| s.bg(hover)))
                .child(icon(glyph, 16., t.accent))
                .child(div().flex_1().child(label))
        };
        div()
            .flex()
            .flex_col()
            .w(px(220.))
            .flex_none()
            .h_full()
            .pt(px(TOOLBAR_HEIGHT))
            .px(px(10.))
            .gap(px(2.))
            .bg(t.sidebar)
            .border_r_1()
            .border_color(t.edge)
            .child(
                div()
                    .px_2()
                    .pt_2()
                    .pb_1()
                    .text_size(t.small)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.secondary)
                    .child("Rip"),
            )
            .child(
                item(
                    "records",
                    "disc",
                    "Records",
                    matches!(self.page, Page::Records | Page::Album(_)),
                )
                .on_click(cx.listener(|rip, _, _, cx| rip.show(Page::Records, cx))),
            )
            .child(
                item(
                    "recording",
                    "record",
                    "Recording",
                    matches!(self.page, Page::Record(_)),
                )
                .when(recording, |d| {
                    d.child(div().size(px(8.)).rounded_full().bg(t.red))
                })
                .on_click(cx.listener(|rip, _, _, cx| {
                    let album = rip.taking().map(str::to_string);
                    rip.show(Page::Record(album), cx)
                })),
            )
    }

    /// The toolbar over the content, as macOS 15's: back from a pushed page, the player, the page's actions.
    fn toolbar(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let back = match &self.page {
            Page::Records | Page::Record(None) => None,
            Page::Album(_) => Some(Page::Records),
            Page::Record(Some(id)) => Some(Page::Album(id.clone())),
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(TOOLBAR_HEIGHT))
            .px_3()
            .bg(t.toolbar)
            .border_b_1()
            .border_color(t.edge)
            .child(div().w(px(96.)).flex().children(back.map(|back| {
                tool(t, "back", "chevron-left", 15., t.secondary, 28.)
                    .on_click(cx.listener(move |rip, _, _, cx| rip.show(back.clone(), cx)))
            })))
            .child(self.player_bar(t, cx))
            .child(div().w(px(96.)).flex().justify_end().children(
                (self.page == Page::Records).then(|| {
                    tool(t, "new-record", "plus", 15., t.secondary, 28.)
                        .on_click(cx.listener(|rip, _, _, cx| rip.new_record(cx)))
                }),
            ))
    }

    /// `MacPlayer`, as Music's in macOS 15: the transport, the song with its progress, then what plays next.
    fn player_bar(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let player = &self.player;
        let song = player.current();
        let has_song = song.is_some();
        let control =
            |id: &'static str, glyph: &'static str, size: f32, colour: Hsla, side: f32| {
                tool(t, id, glyph, size, colour, side).when(!has_song, |d| d.opacity(0.3))
            };
        let toggled = |on: bool| {
            if on && has_song {
                t.accent
            } else {
                t.secondary
            }
        };
        let transport = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                control("shuffle", "shuffle", 16., toggled(player.shuffle), 28.).on_click(
                    cx.listener(|rip, _, _, cx| {
                        rip.player.shuffle = !rip.player.shuffle;
                        cx.notify();
                    }),
                ),
            )
            .child(
                control("previous", "backward", 20., t.text, 32.)
                    .on_click(cx.listener(|rip, _, _, cx| rip.play_with(cx, Player::previous))),
            )
            .child(
                control(
                    "play",
                    if player.playing { "pause" } else { "play" },
                    24.,
                    t.text,
                    34.,
                )
                .on_click(cx.listener(|rip, _, _, cx| rip.play_with(cx, Player::toggle))),
            )
            .child(
                control("next", "forward", 20., t.text, 32.)
                    .on_click(cx.listener(|rip, _, _, cx| rip.play_with(cx, Player::next))),
            )
            .child(
                control(
                    "repeat",
                    if player.repeat == Repeat::One {
                        "repeat-one"
                    } else {
                        "repeat"
                    },
                    16.,
                    toggled(player.repeat != Repeat::Off),
                    28.,
                )
                .on_click(cx.listener(|rip, _, _, cx| {
                    rip.player.repeat = match rip.player.repeat {
                        Repeat::Off => Repeat::All,
                        Repeat::All => Repeat::One,
                        Repeat::One => Repeat::Off,
                    };
                    cx.notify();
                })),
            );
        let hovered = self.player_hovered;
        let display = div()
            .id("now-playing")
            .flex()
            .w(px(420.))
            .h(px(42.))
            .rounded(px(7.))
            .overflow_hidden()
            .bg(t.well)
            .border_1()
            .border_color(t.edge)
            .on_hover(cx.listener(|rip, hovered: &bool, _, cx| {
                rip.player_hovered = *hovered;
                cx.notify();
            }))
            .map(|d| match song {
                None => d
                    .items_center()
                    .justify_center()
                    .child(icon("disc", 20., t.tertiary)),
                Some(song) => {
                    let fraction = (player.elapsed / song.seconds().max(1.)).clamp(0., 1.) as f32;
                    let subtitle = [song.artist.as_str(), song.album_title.as_str()]
                        .iter()
                        .filter(|s| !s.is_empty())
                        .copied()
                        .collect::<Vec<_>>()
                        .join(" — ");
                    let time = |text: String, end: bool| {
                        div()
                            .w(px(26.))
                            .flex()
                            .when(end, |d| d.justify_end())
                            .text_size(px(9.))
                            .text_color(t.secondary)
                            .when(!hovered, |d| d.opacity(0.))
                            .child(text)
                    };
                    let bounds = self.progress.clone();
                    let seek = div()
                        .id("progress")
                        .relative()
                        .flex()
                        .flex_1()
                        .items_center()
                        .h(px(10.))
                        .cursor_pointer()
                        .child(
                            canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                                .absolute()
                                .size_full(),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(if hovered { 5. } else { 3. }))
                                .rounded(px(2.))
                                .overflow_hidden()
                                .bg(t.separator)
                                .child(div().h_full().w(relative(fraction)).bg(t.secondary)),
                        )
                        .when(hovered, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .left(relative(fraction))
                                    .ml(px(-4.))
                                    .size(px(9.))
                                    .rounded_full()
                                    .bg(gpui::white())
                                    .border_1()
                                    .border_color(t.edge)
                                    .shadow_sm(),
                            )
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|rip, event: &MouseDownEvent, _, cx| {
                                let b = rip.progress.get();
                                let fraction =
                                    (event.position.x - b.origin.x) / b.size.width.max(px(1.));
                                rip.play_with(cx, |player| player.seek(f64::from(fraction)));
                            }),
                        );
                    d.child(cover(t, song.cover.clone(), 42., 0., "note"))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .justify_end()
                                .px_2()
                                .pb(px(5.))
                                .child(
                                    div()
                                        .flex()
                                        .justify_center()
                                        .h(px(14.))
                                        .truncate()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(song.title.clone()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .justify_center()
                                        .h(px(13.))
                                        .truncate()
                                        .text_size(px(11.))
                                        .text_color(t.secondary)
                                        .child(subtitle),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(time(minutes(player.elapsed), true))
                                        .child(seek)
                                        .child(time(
                                            format!(
                                                "−{}",
                                                minutes(song.seconds() - player.elapsed)
                                            ),
                                            false,
                                        )),
                                ),
                        )
                }
            });
        let queue = div()
            .relative()
            .child(
                tool(
                    t,
                    "queue",
                    "list",
                    17.,
                    if self.queue_open {
                        t.accent
                    } else {
                        t.secondary
                    },
                    28.,
                )
                .on_click(cx.listener(|rip, _, _, cx| {
                    rip.queue_open = !rip.queue_open;
                    cx.notify();
                })),
            )
            .when(self.queue_open, |d| d.child(self.queue_popover(t, cx)));
        div()
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(18.))
            .child(transport)
            .child(display)
            .child(queue)
    }

    /// `QueuePopover`: the songs after the one playing.
    fn queue_popover(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<AnyElement> = self
            .player
            .queue
            .iter()
            .skip(self.player.index + 1)
            .enumerate()
            .map(|(i, song)| {
                song_row(
                    t,
                    cover(t, song.cover.clone(), 40., 6., "note"),
                    song.title.clone(),
                    [
                        song.artist.clone(),
                        song.position.clone(),
                        minutes(song.seconds()),
                    ]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · "),
                    None,
                    i > 0,
                )
                .h(px(56.))
                .into_any_element()
            })
            .collect();
        let empty = rows.is_empty();
        deferred(
            anchored().snap_to_window().child(
                div()
                    .id("queue-popover")
                    .mt(px(32.))
                    .w(px(340.))
                    .max_h(px(420.))
                    .overflow_y_scroll()
                    .p_3()
                    .rounded(px(12.))
                    .bg(t.group)
                    .border_1()
                    .border_color(t.edge)
                    .shadow_lg()
                    .on_mouse_down_out(cx.listener(|rip, _, _, cx| {
                        rip.queue_open = false;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .pb_1()
                            .text_size(px(15.))
                            .font_weight(FontWeight::BOLD)
                            .child("Playing Next"),
                    )
                    .when(empty, |d| {
                        d.child(
                            div()
                                .py_4()
                                .flex()
                                .justify_center()
                                .text_color(t.secondary)
                                .child("Nothing playing next"),
                        )
                    })
                    .children(rows),
            ),
        )
    }

    /// `MacRecords`: the records, each with its state in a column on the right.
    fn records(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        if self.albums.is_empty() {
            return unavailable(t, "disc", "No records yet", None);
        }
        let last = self.albums.len() - 1;
        let count = match self.albums.len() {
            1 => "1 record".to_string(),
            n => format!("{n} records"),
        };
        div()
            .id("records-list")
            .size_full()
            .overflow_y_scroll()
            .px(px(22.))
            .pb(px(24.))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap_2()
                    .pt(px(24.))
                    .pb(px(12.))
                    .px(px(10.))
                    .child(
                        div()
                            .text_size(px(26.))
                            .line_height(px(32.))
                            .font_weight(FontWeight::BOLD)
                            .child("Records"),
                    )
                    .child(div().pb(px(6.)).text_color(t.secondary).child(count)),
            )
            .children(self.albums.iter().enumerate().map(|(i, album)| {
                let id = album.id.clone();
                let hover = t.hover;
                div()
                    .id(("record", i))
                    .px(px(10.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(song_row(
                        t,
                        cover(t, self.cover(album), 48., 10., "note"),
                        untitled(&album.title),
                        unknown_artist(&album.artist),
                        Some(
                            div()
                                .w(px(96.))
                                .flex_none()
                                .flex()
                                .justify_end()
                                .children(self.state(t, album))
                                .into_any_element(),
                        ),
                        i < last,
                    ))
                    .on_click(
                        cx.listener(move |rip, _, _, cx| rip.show(Page::Album(id.clone()), cx)),
                    )
            }))
            .into_any_element()
    }

    fn state(&self, t: &Theme, album: &Album) -> Option<AnyElement> {
        if let Some(progress) = self.exporting(&album.id) {
            return Some(progress_bar(t, progress.as_ref(), 80.));
        }
        if matches!(&self.phase, Phase::Recording { album: id, .. } if *id == album.id) {
            return Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(t.small)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.red)
                    .child(div().size(px(8.)).rounded_full().bg(t.red))
                    .child("Recording")
                    .into_any_element(),
            );
        }
        if matches!(album.export_state(), ExportState::Current { .. }) {
            return Some(icon("check-circle", 16., t.accent).into_any_element());
        }
        let sides = match album.sides.len() {
            0 => return None,
            1 => "1 side".to_string(),
            n => format!("{n} sides"),
        };
        Some(
            div()
                .text_size(t.small)
                .text_color(t.secondary)
                .child(sides)
                .into_any_element(),
        )
    }

    /// `AlbumView`'s Mac page: its header, its sides, and recording another.
    fn album_page(&self, t: &Theme, album: &Album, cx: &mut Context<Self>) -> AnyElement {
        let release = [
            album.year.clone(),
            [album.label.as_str(), album.catalogue_number.as_str()]
                .iter()
                .filter(|s| !s.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join(" "),
            album.country.clone(),
            album.size.clone(),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        let source = if album.discogs_id.is_some() {
            "Discogs"
        } else if album.musicbrainz_id.is_some() {
            "MusicBrainz"
        } else {
            "Not identified"
        };
        let more = self.taking().is_none() && !album.sides.is_empty();
        div()
            .id("album-page")
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(28.))
                    .max_w(px(1000.))
                    .px(px(32.))
                    .pt(px(24.))
                    .pb(px(32.))
                    .child(
                        div()
                            .flex()
                            .gap(px(28.))
                            .child(
                                div()
                                    .rounded(px(12.))
                                    .when(album.cover.is_some(), |d| d.shadow_lg())
                                    .child(cover(t, self.cover(album), 240., 12., "disc")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h(px(240.))
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(px(26.))
                                            .line_height(px(32.))
                                            .font_weight(FontWeight::BOLD)
                                            .child(untitled(&album.title)),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(17.))
                                            .line_height(px(22.))
                                            .text_color(t.accent)
                                            .child(unknown_artist(&album.artist)),
                                    )
                                    .when(!release.is_empty(), |d| {
                                        d.child(
                                            div().truncate().text_color(t.secondary).child(release),
                                        )
                                    })
                                    .child(
                                        div().flex().child(
                                            div()
                                                .px_2()
                                                .py(px(3.))
                                                .rounded_full()
                                                .bg(t.fill)
                                                .text_size(t.small)
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(t.secondary)
                                                .child(source),
                                        ),
                                    )
                                    .child(div().flex_1().min_h(px(16.)))
                                    .child(self.actions(t, album, cx)),
                            ),
                    )
                    .child(self.sides(t, album, cx))
                    .when(more, |d| {
                        d.child(div().flex().gap(px(10.)).child(self.record_link(
                            t,
                            album,
                            false,
                            "record-more",
                            cx,
                        )))
                    }),
            )
            .into_any_element()
    }

    /// `recordLink`: record the next side, follow the one recording, or go to another album's recording.
    fn record_link(
        &self,
        t: &Theme,
        album: &Album,
        prominent: bool,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (label, target) = match self.taking() {
            Some(other) if other != album.id => {
                ("Go to the recording".to_string(), other.to_string())
            }
            Some(_) => (
                format!("Recording side {}", side_name(album.sides.len())),
                album.id.clone(),
            ),
            None => (
                format!("Record side {}", side_name(album.sides.len())),
                album.id.clone(),
            ),
        };
        button(
            t,
            id,
            Some("record"),
            label,
            prominent,
            true,
            cx.listener(move |rip, _, _, cx| rip.show(Page::Record(Some(target.clone())), cx)),
        )
        .into_any_element()
    }

    /// The primary action, then recording another side.
    fn actions(&self, t: &Theme, album: &Album, cx: &mut Context<Self>) -> impl IntoElement {
        let caption = |text: String| div().text_size(t.small).text_color(t.secondary).child(text);
        let primary = if self.taking().is_some() || album.sides.is_empty() {
            self.record_link(t, album, true, "record-link", cx)
        } else if let Some(progress) = self.exporting(&album.id) {
            let left = progress
                .as_ref()
                .and_then(|p| p.seconds_left)
                .map(|s| format!("About {} left", minutes(s)));
            div()
                .w(px(220.))
                .pt(px(2.))
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(div().text_size(t.small).child("Exporting…"))
                .child(progress_bar(t, progress.as_ref(), 220.))
                .children(
                    left.map(|left| div().text_size(px(10.)).text_color(t.secondary).child(left)),
                )
                .into_any_element()
        } else if matches!(album.export_state(), ExportState::Current { .. }) {
            let id = album.id.clone();
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(button(
                    t,
                    "play-album",
                    Some("play"),
                    "Play",
                    true,
                    true,
                    cx.listener(move |rip, _, _, cx| rip.play_album(&id, 0, cx)),
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(t.small)
                        .text_color(t.secondary)
                        .child(icon("check-circle", 11., t.secondary))
                        .child("Exported"),
                )
                .into_any_element()
        } else {
            let id = album.id.clone();
            let takes = album.sides.iter().all(|side| self.has_take(album, side));
            let label = if album.last_export.is_none() {
                "Export"
            } else {
                "Export again"
            };
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(button(
                    t,
                    "export",
                    Some("export"),
                    label,
                    true,
                    takes && matches!(self.phase, Phase::Idle),
                    cx.listener(move |rip, _, _, cx| rip.export(id.clone(), cx)),
                ))
                .child(caption(
                    match (takes, album.format) {
                        (false, _) => "Recordings not on this device",
                        (true, Format::Flac) => "FLAC",
                        (true, Format::Alac) => "ALAC",
                    }
                    .to_string(),
                ))
                .into_any_element()
        };
        div()
            .flex()
            .items_start()
            .gap(px(10.))
            .child(primary)
            .when(self.taking().is_none() && !album.sides.is_empty(), |d| {
                d.child(self.record_link(t, album, false, "record-next", cx))
            })
    }

    fn sides(&self, t: &Theme, album: &Album, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self
            .player
            .current()
            .filter(|song| song.album == album.id)
            .map(|song| (song.side, song.start, song.rate));
        let elapsed = self.player.elapsed;
        // Each playable track's place among the album's songs, which leave out the sides without their take.
        let mut first = 0;
        div()
            .flex()
            .flex_col()
            .gap(px(36.))
            .children(album.sides.iter().enumerate().map(|(s, side)| {
                let name = side_name(s);
                let take = self.has_take(album, side);
                let offset = first;
                if take {
                    first += side.tracks.len();
                }
                let count = side.tracks.len();
                let frames = side.frames.max(1) as f32;
                let cuts: Vec<f32> = side.tracks.iter().skip(1).map(|t| t.start as f32 / frames).collect();
                let played = current.filter(|(cs, ..)| *cs == s).map(|(_, start, rate)| {
                    let head = start as f32 + (elapsed as f32) * rate as f32;
                    (start as f32 / frames, head / frames)
                });
                let peaks = self.strips.get(&(album.id.clone(), s)).map(Vec::as_slice).unwrap_or(&[]);
                let tracks = if count == 1 { "1 track".to_string() } else { format!("{count} tracks") };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap(px(6.))
                            .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(format!("Side {name}")))
                            .child(
                                div()
                                    .pb(px(1.))
                                    .text_color(t.secondary)
                                    .child(format!("· {tracks} · {}", duration(side.frames, side.rate))),
                            ),
                    )
                    .when(!take, |d| {
                        d.child(
                            labelled(
                                "info",
                                "This side's recording isn't on this computer: it can't be played or exported here.",
                                t.secondary,
                            )
                            .text_size(t.small),
                        )
                    })
                    .child(
                        div()
                            .rounded(px(8.))
                            .overflow_hidden()
                            .bg(t.well)
                            .px(px(6.))
                            .child(strip(t, peaks, &cuts, played, 56.).when(!take, |d| d.opacity(0.4))),
                    )
                    .child(div().flex().flex_col().children(side.tracks.iter().enumerate().map(|(n, track)| {
                        let row = self
                            .track_row(t, format!("{name}{}", n + 1), n, track, side.rate, current == Some((s, track.start, side.rate)), take, n + 1 < count)
                            .id(("track", s * 1000 + n));
                        if !take {
                            // A listener gives the row the hitbox it needs to stay still under the pointer.
                            return row.on_click(|_, _, _| {});
                        }
                        let id = album.id.clone();
                        let play = album.id.clone();
                        row.on_click(cx.listener(move |rip, event: &ClickEvent, _, cx| {
                            if event.click_count() == 2 {
                                rip.play_album(&id, offset + n, cx)
                            }
                        }))
                        .child(
                            div()
                                .id(("play-track", s * 1000 + n))
                                .absolute()
                                .left(px(10.))
                                .opacity(0.)
                                .group_hover("track", |s| s.opacity(1.))
                                .cursor_pointer()
                                .child(icon("play", 13., t.text))
                                .on_click(cx.listener(move |rip, _, _, cx| rip.play_album(&play, offset + n, cx))),
                        )
                    })))
            }))
    }

    /// `MacTrackRow`: position, title, tempo, key and time on a 34-pt line.
    #[allow(clippy::too_many_arguments)]
    fn track_row(
        &self,
        t: &Theme,
        position: String,
        number: usize,
        track: &Track,
        rate: u32,
        playing: bool,
        playable: bool,
        divider: bool,
    ) -> Div {
        let title = if track.title.is_empty() {
            format!("Track {}", number + 1)
        } else {
            track.title.clone()
        };
        let dim = if playable { t.secondary } else { t.tertiary };
        let hover = t.hover;
        div()
            .relative()
            .group("track")
            .flex()
            .items_center()
            .gap_3()
            .h(px(34.))
            .px(px(10.))
            .rounded(px(6.))
            .when(playable, |d| d.hover(move |s| s.bg(hover)))
            .child(
                div()
                    .id(SharedString::from(format!("position-{position}")))
                    .w(px(32.))
                    .flex_none()
                    .text_color(dim)
                    .when(playable, |d| d.group_hover("track", |s| s.opacity(0.)))
                    .map(|d| {
                        if playing {
                            d.child(icon("speaker", 15., t.accent))
                        } else {
                            d.child(position)
                        }
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(if playing {
                        t.accent
                    } else if playable {
                        t.text
                    } else {
                        t.secondary
                    })
                    .child(title),
            )
            .child(
                div()
                    .w(px(36.))
                    .flex()
                    .justify_end()
                    .text_color(dim)
                    .children(track.bpm.map(|bpm| format!("{}", bpm.round()))),
            )
            .child(
                div().w(px(44.)).children(
                    track
                        .key
                        .as_deref()
                        .filter(|k| !k.is_empty())
                        .map(|k| key_chip(t, k)),
                ),
            )
            .child(
                div()
                    .w(px(48.))
                    .flex()
                    .justify_end()
                    .text_color(dim)
                    .child(duration(track.end - track.start, rate)),
            )
            .when(divider, |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left(px(54.))
                        .right(px(10.))
                        .h(px(1.))
                        .bg(t.separator)
                        .group_hover("track", |s| s.opacity(0.)),
                )
            })
    }

    /// The `Picker`'s menu button: the input chosen, the others in a menu under it, the system's default first.
    fn input_picker(&self, t: &Theme, enabled: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let name = |id: &Option<String>| match id {
            None => "Default".to_string(),
            Some(id) => self
                .inputs
                .iter()
                .find(|i| &i.id == id)
                .map_or_else(|| "Default".to_string(), |i| i.name.clone()),
        };
        let choices: Vec<Option<String>> = std::iter::once(None)
            .chain(self.inputs.iter().map(|i| Some(i.id.clone())))
            .collect();
        let (hover, accent) = (t.hover, t.accent);
        div()
            .relative()
            .child(
                div()
                    .id("input-picker")
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(24.))
                    .pl_2()
                    .pr(px(6.))
                    .rounded(px(6.))
                    .when(!enabled, |d| d.opacity(0.45))
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_click(cx.listener(|rip, _, _, cx| {
                                rip.picking = !rip.picking;
                                cx.notify();
                            }))
                    })
                    .child(name(&self.input))
                    .child(icon("chevrons", 11., t.secondary)),
            )
            .when(self.picking, |d| {
                d.child(deferred(
                    anchored().snap_to_window().child(
                        div()
                            .id("input-menu")
                            .mt(px(26.))
                            .min_w(px(210.))
                            .p(px(5.))
                            .rounded(px(10.))
                            .bg(t.group)
                            .border_1()
                            .border_color(t.edge)
                            .shadow_lg()
                            .on_mouse_down_out(cx.listener(|rip, _, _, cx| {
                                rip.picking = false;
                                cx.notify();
                            }))
                            .children(choices.into_iter().enumerate().map(|(i, choice)| {
                                let chosen = choice == self.input;
                                let label = name(&choice);
                                div()
                                    .id(("input-choice", i))
                                    .group("choice")
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .h(px(24.))
                                    .px_2()
                                    .rounded(px(5.))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(accent).text_color(gpui::white()))
                                    .child(
                                        div()
                                            .w(px(12.))
                                            .when(chosen, |d| d.child(icon("check", 11., t.text))),
                                    )
                                    .child(label)
                                    .on_click(cx.listener(move |rip, _, _, cx| {
                                        rip.input = choice.clone();
                                        rip.picking = false;
                                        cx.notify();
                                    }))
                            })),
                    ),
                ))
            })
    }

    /// `RecordView`: the checklist, the input, the take's time and levels, and its tracks so far; the record button
    /// in the bar under.
    fn record_page(&self, t: &Theme, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let status = match &self.phase {
            Phase::Recording { album, status } if album == id => Some(status),
            _ => None,
        };
        let idle = matches!(self.phase, Phase::Idle);
        let album = self.album(id);
        let first_side = album.is_some_and(|a| a.sides.is_empty());

        let checklist = (first_side && !self.checklist_hidden && status.is_none()).then(|| {
            let items = [
                "Clean the record.",
                "Check the stylus: clean, undamaged.",
                "Set the tracking force and anti-skate as the cartridge's maker says.",
                "Check the speed with a strobe or a test tone.",
                "Set the input level: music peaking around −12 dB.",
            ];
            let link = |id: &'static str, label: &'static str| {
                div()
                    .id(id)
                    .text_color(t.accent)
                    .cursor_pointer()
                    .child(label)
            };
            div()
                .flex()
                .flex_col()
                .child(section_title("Before the first side", 13.))
                .child(group(
                    t,
                    div()
                        .flex()
                        .flex_col()
                        .children(items.iter().map(|item| {
                            form_row()
                                .border_b_1()
                                .border_color(t.separator)
                                .child(icon("circle-check", 16., t.accent))
                                .child(*item)
                        }))
                        .child(
                            form_row()
                                .justify_between()
                                .child(link("checklist-done", "Done").on_click(cx.listener(
                                    |rip, _, _, cx| {
                                        rip.checklist_hidden = true;
                                        cx.notify();
                                    },
                                )))
                                .child(link("checklist-hide", "Don't show again").on_click(
                                    cx.listener(|rip, _, _, cx| {
                                        rip.checklist_hidden = true;
                                        cx.notify();
                                    }),
                                )),
                        ),
                    None,
                ))
        });

        let input = group(
            t,
            form_row()
                .justify_between()
                .child("Input")
                .child(self.input_picker(t, idle, cx)),
            None,
        );

        let mut levels = div().flex().flex_col().gap_3().px_3().py(px(14.));
        if let Some(status) = status.filter(|s| !s.armed) {
            let frames = status.frames.max(1) as f32;
            let cuts: Vec<f32> = status
                .tracks
                .iter()
                .skip(1)
                .map(|t| t.start as f32 / frames)
                .collect();
            levels = levels
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .items_end()
                        .child(
                            div()
                                .text_size(px(44.))
                                .line_height(px(48.))
                                .font_weight(FontWeight::BOLD)
                                .child(duration(status.frames, status.rate)),
                        )
                        .child(
                            div()
                                .pb(px(9.))
                                .text_size(t.small)
                                .text_color(t.secondary)
                                .child(format!("{} kHz · 24-bit", f64::from(status.rate) / 1000.)),
                        ),
                )
                .when(!self.live.is_empty(), |d| {
                    d.child(strip(t, &self.live, &cuts, None, 60.))
                });
        }
        let advice = status.and_then(|s| match s.level_advice {
            Some(LevelAdvice::Hot) => Some((
                "warning",
                "Too hot: lower the input gain, clicks can clip",
                t.red,
            )),
            Some(LevelAdvice::Low) if !s.quiet => {
                Some(("speaker", "Very low: raise the gain", t.orange))
            }
            Some(LevelAdvice::Good) => Some(("check", "Good level", t.green)),
            _ => None,
        });
        levels = levels
            .child(meter(t, "L", status.map(|s| s.left_db)))
            .child(meter(t, "R", status.map(|s| s.right_db)))
            .children(advice.map(|(glyph, text, colour)| labelled(glyph, text, colour)));
        let levels = group(
            t,
            levels,
            Some("Music should peak around −12 dB, in the marked zone."),
        );

        let mut warnings: Vec<AnyElement> = Vec::new();
        if let Some(status) = status {
            if status.armed {
                warnings.push(
                    labelled("hourglass", "Waiting for the record…", t.secondary)
                        .px_3()
                        .into_any_element(),
                );
            }
            if status.dropped > 0 || status.errors > 0 {
                warnings.push(
                    labelled(
                        "warning",
                        format!(
                            "{} frames lost, {} errors: this take has gaps",
                            status.dropped, status.errors
                        ),
                        t.red,
                    )
                    .px_3()
                    .into_any_element(),
                );
            }
            if status.quiet {
                warnings.push(
                    labelled(
                        "speaker",
                        "Very low level: is the input set to Phono?",
                        t.orange,
                    )
                    .px_3()
                    .into_any_element(),
                );
            }
        }

        let tracks = status
            .filter(|s| !s.tracks.is_empty() && !s.armed)
            .map(|status| {
                let side = album.map_or(0, |a| a.sides.len());
                let count = status.tracks.len();
                let art = album.and_then(|a| self.cover(a));
                div()
                    .flex()
                    .flex_col()
                    .child(section_title("Tracks", 15.))
                    .child(group(
                        t,
                        div().px_3().children(status.tracks.iter().enumerate().map(
                            |(i, track)| {
                                let live = i + 1 == count && status.recording;
                                let length =
                                    duration(track.end.saturating_sub(track.start), status.rate);
                                let title = if track.title.is_empty() {
                                    format!("Track {}", i + 1)
                                } else {
                                    track.title.clone()
                                };
                                let trailing = if live {
                                    Some(
                                        div()
                                            .text_size(t.small)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.accent)
                                            .child("Recording")
                                            .into_any_element(),
                                    )
                                } else {
                                    tempo(t, track)
                                };
                                song_row(
                                    t,
                                    cover(t, art.clone(), 48., 10., "note"),
                                    title,
                                    format!("{}{} · {length}", side_name(side), i + 1),
                                    trailing,
                                    i + 1 < count,
                                )
                            },
                        )),
                        Some("Cuts and names may still change until the side is stopped."),
                    ))
            });

        let recording = status.is_some();
        let splitting = matches!(self.phase, Phase::Splitting { .. });
        let other = self.taking().is_some_and(|album| album != id);
        let id = id.to_string();
        let (glyph, label) = match (splitting, recording, status.is_some_and(|s| s.armed)) {
            (true, ..) => (None, "Splitting…"),
            (false, true, true) => (Some("record"), "Record now"),
            (false, true, false) => (Some("stop"), "Stop"),
            (false, false, _) => (Some("record"), "Record"),
        };
        let dock = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_end()
            .h(px(64.))
            .px(px(20.))
            .bg(t.toolbar)
            .border_t_1()
            .border_color(t.edge)
            .child(
                button(
                    t,
                    "dock-record",
                    glyph,
                    label,
                    true,
                    !splitting && !other && (recording || idle),
                    cx.listener(move |rip, _, _, cx| {
                        if matches!(rip.phase, Phase::Recording { .. }) {
                            rip.stop(cx)
                        } else {
                            rip.record(id.clone(), cx)
                        }
                    }),
                )
                .h(px(36.))
                .px(px(24.))
                .font_weight(FontWeight::BOLD)
                .shadow_md(),
            );

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .id("record-page")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_5()
                            .max_w(px(760.))
                            .px(px(32.))
                            .pt(px(20.))
                            .pb(px(24.))
                            .children(checklist)
                            .child(input)
                            .child(levels)
                            .children(warnings)
                            .children(tracks),
                    ),
            )
            .child(dock)
            .into_any_element()
    }
}

impl Render for Rip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::new(window.appearance());
        let page = match &self.page {
            Page::Records => self.records(&t, cx),
            Page::Album(id) => match self.album(id) {
                Some(album) => self.album_page(&t, album, cx),
                None => self.records(&t, cx),
            },
            Page::Record(Some(id)) => self.record_page(&t, &id.clone(), cx),
            Page::Record(None) => unavailable(
                &t,
                "record",
                "Not Recording",
                Some("Open a record and choose Record side."),
            ),
        };
        div()
            .flex()
            .size_full()
            .text_size(t.body)
            .text_color(t.text)
            .child(self.sidebar(&t, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .bg(t.content)
                    .child(self.toolbar(&t, cx))
                    .children(
                        self.message
                            .clone()
                            .map(|message| labelled("warning", message, t.red).px(px(32.)).pt_3()),
                    )
                    .child(div().flex_1().min_h_0().child(page)),
            )
    }
}

fn main() {
    application().with_assets(icons::Icons).run(|cx: &mut App| {
        let (ripper, takes) = match ripper() {
            Ok(ripper) => ripper,
            Err(e) => {
                eprintln!("{e:#}");
                cx.quit();
                return;
            }
        };
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1000.), px(640.))),
                titlebar: Some(theme::titlebar()),
                window_background: theme::window_background(),
                ..Default::default()
            },
            |window, cx| {
                cx.new(|cx| {
                    cx.observe_window_appearance(window, |_, _, cx| cx.notify())
                        .detach();
                    Rip::new(ripper, takes)
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
