#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::Cell;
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
use theme::Theme;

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
        self.page = page;
        self.message = None;
        cx.notify();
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
            Phase::Recording { status, .. } => {
                *status = self.ripper.status();
                if !status.recording {
                    self.stop(cx);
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
    let seconds = (frames as f64 / f64::from(rate.max(1))).round() as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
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
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(30.))
        .px(px(14.))
        .rounded(t.control_radius)
        .whitespace_nowrap()
        .children(glyph.map(|g| icon(g, 14., if prominent { gpui::white() } else { t.accent })))
        .map(|b| {
            if prominent {
                b.bg(t.accent)
                    .text_color(gpui::white())
                    .font_weight(FontWeight::SEMIBOLD)
            } else {
                b.bg(t.fill).text_color(t.accent)
            }
        })
        .when(!enabled, |b| b.opacity(0.45))
        .when(enabled, |b| {
            b.cursor_pointer()
                .hover(|s| s.opacity(0.85))
                .on_click(on_click)
        })
        .child(label.into())
}

/// The album's cover, else `Cover`'s placeholder on the fill.
fn cover(t: &Theme, path: Option<PathBuf>, side: f32, radius: f32) -> AnyElement {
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
                    .child(icon("note", side * 0.4, t.secondary)),
            )
            .into_any_element(),
    }
}

/// `SongRow`: a 64-pt row with artwork, title over subtitle, and what trails them.
fn song_row(
    t: &Theme,
    art: AnyElement,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    trailing: Option<AnyElement>,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .min_h(px(64.))
        .child(art)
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
        .children(trailing)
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
fn group(t: &Theme, rows: impl IntoIterator<Item = AnyElement>, footer: Option<&str>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .p_3()
                .rounded(t.group_radius)
                .bg(t.group)
                .children(rows),
        )
        .children(footer.map(|footer| {
            div()
                .px_3()
                .text_size(t.small)
                .text_color(t.secondary)
                .child(footer.to_string())
        }))
}

/// From −60 to 0 dB, the target zone from −18 to −6 marked.
fn meter(t: &Theme, channel: &'static str, db: f32) -> AnyElement {
    let x = |db: f32| ((db + 60.) / 60.).clamp(0., 1.);
    let colour: Hsla = if db > -3. {
        t.red
    } else if db > -6. {
        t.yellow
    } else {
        t.green
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(px(12.))
                .text_size(t.small)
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
                .bg(t.fill)
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .h_full()
                        .left(relative(x(-18.)))
                        .w(relative(x(-6.) - x(-18.)))
                        .bg(t.green.opacity(0.25)),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .h_full()
                        .rounded(px(3.))
                        .w(relative(x(db)))
                        .bg(colour),
                ),
        )
        .child(
            div()
                .w(px(28.))
                .flex()
                .justify_end()
                .text_size(t.small)
                .text_color(t.secondary)
                .child(if db <= -90. {
                    "−∞".to_string()
                } else {
                    format!("{db:.0}")
                }),
        )
        .into_any_element()
}

impl Rip {
    fn sidebar(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let recording = matches!(self.phase, Phase::Recording { .. });
        let item = |id: &'static str, glyph: &'static str, label: &'static str, selected: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_2()
                .h(px(28.))
                .px_2()
                .rounded(px(6.))
                .when(selected, |d| d.bg(t.selection))
                .when(!selected, |d| d.hover(|s| s.bg(t.hover)))
                .cursor_pointer()
                .child(icon(glyph, 16., t.accent))
                .child(div().flex_1().child(label))
        };
        div()
            .flex()
            .flex_col()
            .w(px(220.))
            .flex_none()
            .h_full()
            .pt(t.titlebar_inset)
            .px_2()
            .gap(px(2.))
            .bg(t.sidebar)
            .border_r_1()
            .border_color(t.separator)
            .child(
                div()
                    .px_2()
                    .pt_2()
                    .pb_1()
                    .text_size(t.small)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.tertiary)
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

    /// The toolbar over the content: back from a pushed page, the page's actions.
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
            .justify_between()
            .h(px(52.))
            .px_4()
            .child(div().w(px(160.)).children(back.map(|back| {
                div()
                    .id("back")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hover))
                    .child(icon("chevron-left", 15., t.secondary))
                    .on_click(cx.listener(move |rip, _, _, cx| rip.show(back.clone(), cx)))
            })))
            .child(self.player_bar(t, cx))
            .child(div().w(px(160.)).flex().justify_end().children(
                (self.page == Page::Records).then(|| {
                    button(
                        t,
                        "new-record",
                        Some("plus"),
                        "New Record",
                        false,
                        true,
                        cx.listener(|rip, _, _, cx| rip.new_record(cx)),
                    )
                }),
            ))
    }

    /// `MacPlayer`, as Music's: the transport, the song with its progress, then what plays next.
    fn player_bar(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let player = &self.player;
        let song = player.current();
        let has_song = song.is_some();
        let control = |id: &'static str, glyph: &'static str, size: f32, colour: Hsla| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .size(px(size + 8.))
                .when(has_song, |d| d.cursor_pointer().hover(|s| s.opacity(0.7)))
                .when(!has_song, |d| d.opacity(0.35))
                .child(icon(glyph, size, colour))
        };
        let toggled = |on: bool| if on { t.accent } else { t.secondary };
        let transport = div()
            .flex()
            .items_center()
            .gap(px(14.))
            .child(
                control("shuffle", "shuffle", 14., toggled(player.shuffle)).on_click(cx.listener(
                    |rip, _, _, cx| {
                        rip.player.shuffle = !rip.player.shuffle;
                        cx.notify();
                    },
                )),
            )
            .child(
                control("previous", "backward", 18., t.text)
                    .on_click(cx.listener(|rip, _, _, cx| rip.play_with(cx, Player::previous))),
            )
            .child(
                control(
                    "play",
                    if player.playing { "pause" } else { "play" },
                    22.,
                    t.text,
                )
                .on_click(cx.listener(|rip, _, _, cx| rip.play_with(cx, Player::toggle))),
            )
            .child(
                control("next", "forward", 18., t.text)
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
                    14.,
                    toggled(player.repeat != Repeat::Off),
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
        let display = div()
            .id("now-playing")
            .flex()
            .items_center()
            .w(px(420.))
            .h(px(40.))
            .rounded(px(6.))
            .overflow_hidden()
            .bg(t.fill)
            .border_1()
            .border_color(t.separator)
            .on_hover(cx.listener(|rip, hovered: &bool, _, cx| {
                rip.player_hovered = *hovered;
                cx.notify();
            }))
            .map(|d| match song {
                None => d.justify_center().child(icon("disc", 20., t.tertiary)),
                Some(song) => {
                    let fraction = (player.elapsed / song.seconds().max(1.)).clamp(0., 1.);
                    let subtitle = [song.artist.as_str(), song.album_title.as_str()]
                        .iter()
                        .filter(|s| !s.is_empty())
                        .copied()
                        .collect::<Vec<_>>()
                        .join(" — ");
                    let time = |text: String| {
                        div()
                            .w(px(34.))
                            .flex()
                            .justify_center()
                            .text_size(px(9.))
                            .text_color(t.secondary)
                            .child(text)
                    };
                    let bounds = self.progress.clone();
                    let progress =
                        div()
                            .id("progress")
                            .relative()
                            .flex()
                            .flex_1()
                            .items_center()
                            .h(px(6.))
                            .cursor_pointer()
                            .child(
                                canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                                    .absolute()
                                    .size_full(),
                            )
                            .child(
                                div().w_full().h(px(2.)).bg(t.fill).child(
                                    div().h_full().w(relative(fraction as f32)).bg(t.secondary),
                                ),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|rip, event: &MouseDownEvent, _, cx| {
                                    let b = rip.progress.get();
                                    let fraction =
                                        (event.position.x - b.origin.x) / b.size.width.max(px(1.));
                                    rip.play_with(cx, |player| player.seek(f64::from(fraction)));
                                }),
                            );
                    d.child(match &song.cover {
                        Some(path) => div()
                            .size(px(40.))
                            .flex_none()
                            .child(img(path.clone()).size_full().object_fit(ObjectFit::Cover))
                            .into_any_element(),
                        None => div()
                            .size(px(40.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(t.fill)
                            .child(icon("note", 16., t.secondary))
                            .into_any_element(),
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .justify_end()
                            .child(
                                div()
                                    .flex()
                                    .justify_center()
                                    .truncate()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(song.title.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .justify_center()
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(t.secondary)
                                    .child(subtitle),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .h(px(8.))
                                    .when(self.player_hovered, |d| {
                                        d.child(time(minutes(player.elapsed)))
                                    })
                                    .child(progress)
                                    .when(self.player_hovered, |d| {
                                        d.child(time(format!(
                                            "−{}",
                                            minutes(song.seconds() - player.elapsed)
                                        )))
                                    }),
                            ),
                    )
                }
            });
        let queue = div()
            .relative()
            .child(
                control("queue", "list", 15., toggled(self.queue_open)).on_click(cx.listener(
                    |rip, _, _, cx| {
                        rip.queue_open = !rip.queue_open;
                        cx.notify();
                    },
                )),
            )
            .when(self.queue_open, |d| d.child(self.queue_popover(t, cx)));
        div()
            .flex()
            .items_center()
            .gap(px(18.))
            .child(transport)
            .child(display)
            .child(queue)
    }

    /// `QueuePopover`: the songs after the one playing.
    fn queue_popover(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let upcoming = self.player.queue.iter().skip(self.player.index + 1);
        deferred(
            anchored().snap_to_window().child(
                div()
                    .id("queue-popover")
                    .mt(px(30.))
                    .w(px(340.))
                    .max_h(px(420.))
                    .overflow_y_scroll()
                    .p_3()
                    .rounded(px(10.))
                    .bg(t.bar)
                    .border_1()
                    .border_color(t.separator)
                    .shadow_lg()
                    .on_mouse_down_out(cx.listener(|rip, _, _, cx| {
                        rip.queue_open = false;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .pb_1()
                            .text_size(t.section)
                            .font_weight(FontWeight::BOLD)
                            .child("Playing Next"),
                    )
                    .map(|d| {
                        let rows: Vec<AnyElement> = upcoming
                            .map(|song| {
                                song_row(
                                    t,
                                    cover(t, song.cover.clone(), 40., 6.),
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
                                )
                                .into_any_element()
                            })
                            .collect();
                        if rows.is_empty() {
                            d.child(
                                div()
                                    .py_4()
                                    .flex()
                                    .justify_center()
                                    .text_color(t.secondary)
                                    .child("Nothing playing next"),
                            )
                        } else {
                            d.children(rows)
                        }
                    }),
            ),
        )
    }

    /// `MacRecords`: the records, each with its state.
    fn records(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        if self.albums.is_empty() {
            return unavailable(t, "disc", "No records yet", None);
        }
        let last = self.albums.len() - 1;
        div()
            .id("records-list")
            .flex()
            .flex_col()
            .size_full()
            .px_3()
            .overflow_y_scroll()
            .children(self.albums.iter().enumerate().map(|(i, album)| {
                let id = album.id.clone();
                div()
                    .id(("record", i))
                    .px_2()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hover))
                    .child(
                        song_row(
                            t,
                            cover(t, self.cover(album), 48., 10.),
                            untitled(&album.title),
                            unknown_artist(&album.artist),
                            self.state(t, album),
                        )
                        .when(i < last, |r| r.border_b_1().border_color(t.separator)),
                    )
                    .on_click(
                        cx.listener(move |rip, _, _, cx| rip.show(Page::Album(id.clone()), cx)),
                    )
            }))
            .into_any_element()
    }

    fn state(&self, t: &Theme, album: &Album) -> Option<AnyElement> {
        let small = |text: String, colour: Hsla| {
            div()
                .text_size(t.small)
                .text_color(colour)
                .child(text)
                .into_any_element()
        };
        if let Some(progress) = self.exporting(&album.id) {
            return Some(progress_bar(t, progress.as_ref(), 80.));
        }
        if matches!(&self.phase, Phase::Recording { album: id, .. } if *id == album.id) {
            return Some(
                div()
                    .text_size(t.small)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.red)
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().size(px(7.)).rounded_full().bg(t.red))
                    .child("Recording")
                    .into_any_element(),
            );
        }
        if matches!(album.export_state(), ExportState::Current { .. }) {
            return Some(icon("check-circle", 16., t.accent).into_any_element());
        }
        match album.sides.len() {
            0 => None,
            1 => Some(small("1 side".into(), t.secondary)),
            n => Some(small(format!("{n} sides"), t.secondary)),
        }
    }

    /// `AlbumView`'s Mac page: its header and its sides.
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
                    .pb(px(32.))
                    .child(
                        div()
                            .flex()
                            .gap(px(28.))
                            .child(
                                div()
                                    .shadow_lg()
                                    .rounded(px(12.))
                                    .child(match self.cover(album) {
                                        Some(path) => cover(t, Some(path), 240., 12.),
                                        // `AlbumView`'s own placeholder: a disc, not a note.
                                        None => div()
                                            .size(px(240.))
                                            .rounded(px(12.))
                                            .bg(t.content)
                                            .child(
                                                div()
                                                    .size_full()
                                                    .rounded(px(12.))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .bg(t.fill)
                                                    .child(icon("disc", 64., t.secondary)),
                                            )
                                            .into_any_element(),
                                    }),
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
                                            .text_size(t.large)
                                            .font_weight(FontWeight::BOLD)
                                            .child(untitled(&album.title)),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(t.subtitle)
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
                    .child(self.sides(t, album, cx)),
            )
            .into_any_element()
    }

    /// The primary action, then recording another side.
    fn actions(&self, t: &Theme, album: &Album, cx: &mut Context<Self>) -> impl IntoElement {
        let taking = self.taking();
        let next = side_name(album.sides.len());
        let record_link = |prominent: bool| {
            let (label, target) = match taking {
                Some(other) if other != album.id => {
                    ("Go to the recording".to_string(), other.to_string())
                }
                Some(_) => (
                    format!("Recording side {}", side_name(album.sides.len())),
                    album.id.clone(),
                ),
                None => (format!("Record side {next}"), album.id.clone()),
            };
            button(
                t,
                "record-link",
                Some("record"),
                label,
                prominent,
                true,
                cx.listener(move |rip, _, _, cx| rip.show(Page::Record(Some(target.clone())), cx)),
            )
            .into_any_element()
        };
        let primary = if taking.is_some() || album.sides.is_empty() {
            record_link(true)
        } else if let Some(progress) = self.exporting(&album.id) {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_size(t.small).child("Exporting…"))
                .child(progress_bar(t, progress.as_ref(), 200.))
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
                        .text_size(t.small)
                        .text_color(t.secondary)
                        .child("✓ Exported"),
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
                .child(div().text_size(t.small).text_color(t.secondary).child(
                    match (takes, album.format) {
                        (false, _) => "Recordings not on this device",
                        (true, Format::Flac) => "FLAC",
                        (true, Format::Alac) => "ALAC",
                    },
                ))
                .into_any_element()
        };
        div()
            .flex()
            .items_start()
            .gap(px(10.))
            .child(primary)
            .when(taking.is_none() && !album.sides.is_empty(), |d| {
                d.child(record_link(false))
            })
    }

    fn sides(&self, t: &Theme, album: &Album, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self
            .player
            .current()
            .filter(|song| song.album == album.id)
            .map(|song| (song.side, song.start));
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
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(t.section)
                                    .font_weight(FontWeight::BOLD)
                                    .child(format!("Side {name}")),
                            )
                            .child(div().pb(px(1.)).text_color(t.secondary).child(format!(
                                "· {} tracks · {}",
                                count,
                                duration(side.frames, side.rate)
                            ))),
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
                    .child(div().flex().flex_col().children(side.tracks.iter().enumerate().map(
                        |(n, track)| {
                            let row = track_row(
                                t,
                                format!("{name}{}", n + 1),
                                n,
                                track,
                                side.rate,
                                current == Some((s, track.start)),
                                take,
                            )
                            .id(("track", s * 1000 + n))
                            .when(n + 1 < count, |r| {
                                r.child(
                                    div()
                                        .absolute()
                                        .bottom_0()
                                        .left(px(54.))
                                        .right_0()
                                        .h(px(1.))
                                        .bg(t.separator)
                                        .group_hover("track", |s| s.opacity(0.)),
                                )
                            });
                            if !take {
                                return row;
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
                                    .child(icon("play", 12., t.accent))
                                    .on_click(cx.listener(move |rip, _, _, cx| {
                                        rip.play_album(&play, offset + n, cx)
                                    })),
                            )
                        },
                    )))
            }))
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
        div()
            .relative()
            .child(
                div()
                    .id("input-picker")
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py(px(2.))
                    .rounded(px(5.))
                    .when(!enabled, |d| d.opacity(0.45))
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(t.hover))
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
                            .min_w(px(200.))
                            .p_1()
                            .rounded(px(8.))
                            .bg(t.bar)
                            .border_1()
                            .border_color(t.separator)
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
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .h(px(24.))
                                    .px_2()
                                    .rounded(px(4.))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.accent).text_color(gpui::white()))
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

    /// `RecordView`: the input, the take's time and levels, and its tracks so far; the record button in the bar under.
    fn record_page(&self, t: &Theme, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let status = match &self.phase {
            Phase::Recording { album, status } if album == id => Some(status),
            _ => None,
        };
        let idle = matches!(self.phase, Phase::Idle);
        let inputs = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child("Input")
            .child(self.input_picker(t, idle, cx))
            .into_any_element();

        let mut levels: Vec<AnyElement> = Vec::new();
        if let Some(status) = status.filter(|s| !s.armed) {
            levels.push(
                div()
                    .flex()
                    .justify_between()
                    .items_end()
                    .child(
                        div()
                            .text_size(px(44.))
                            .font_weight(FontWeight::BOLD)
                            .child(duration(status.frames, status.rate)),
                    )
                    .child(
                        div()
                            .pb(px(9.))
                            .text_size(t.small)
                            .text_color(t.secondary)
                            .child(format!("{} kHz · 24-bit", f64::from(status.rate) / 1000.)),
                    )
                    .into_any_element(),
            );
        }
        levels.push(meter(t, "L", status.map_or(-90., |s| s.left_db)));
        levels.push(meter(t, "R", status.map_or(-90., |s| s.right_db)));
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
        levels.extend(
            advice.map(|(glyph, text, colour)| labelled(glyph, text, colour).into_any_element()),
        );

        let mut warnings: Vec<AnyElement> = Vec::new();
        if let Some(status) = status {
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
                    .into_any_element(),
                );
            }
        }

        let tracks = status.filter(|s| !s.tracks.is_empty()).map(|status| {
            let side = self.album(id).map_or(0, |a| a.sides.len());
            let count = status.tracks.len();
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_size(t.section)
                        .font_weight(FontWeight::BOLD)
                        .child("Tracks"),
                )
                .child(group(
                    t,
                    status.tracks.iter().enumerate().map(|(i, track)| {
                        let playing = i + 1 == count && status.recording;
                        let length = duration(track.end.saturating_sub(track.start), status.rate);
                        let title = if track.title.is_empty() {
                            format!("Track {}", i + 1)
                        } else {
                            track.title.clone()
                        };
                        let trailing = if playing {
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
                            cover(t, self.album(id).and_then(|a| self.cover(a)), 48., 10.),
                            title,
                            format!("{}{} · {length}", side_name(side), i + 1),
                            trailing,
                        )
                        .into_any_element()
                    }),
                    Some("Cuts and names may still change until the side is stopped."),
                ))
        });

        let recording = status.is_some();
        let splitting = matches!(self.phase, Phase::Splitting { .. });
        let other = self.taking().is_some_and(|album| album != id);
        let id = id.to_string();
        let dock = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_end()
            .h(px(64.))
            .px(px(20.))
            .bg(t.bar)
            .border_t_1()
            .border_color(t.separator)
            .child(
                button(
                    t,
                    "dock-record",
                    (!splitting).then_some(if recording { "stop" } else { "record" }),
                    if splitting {
                        "Splitting…"
                    } else if recording {
                        "Stop"
                    } else {
                        "Record"
                    },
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
                .px(px(24.)),
            );

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div().id("record-page").flex_1().overflow_y_scroll().child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_5()
                        .max_w(px(720.))
                        .px(px(32.))
                        .pb(px(24.))
                        .child(group(t, [inputs], None))
                        .child(group(
                            t,
                            levels,
                            Some("Music should peak around −12 dB, in the marked zone."),
                        ))
                        .children(warnings)
                        .children(tracks),
                ),
            )
            .child(dock)
            .into_any_element()
    }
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
        .h(px(6.))
        .rounded(px(3.))
        .bg(t.fill)
        .child(
            div()
                .h_full()
                .rounded(px(3.))
                .w(relative(done))
                .bg(t.accent),
        )
        .into_any_element()
}

/// `MacTrackRow`: position, title, tempo, key and time on a 34-pt line.
fn track_row(
    t: &Theme,
    position: String,
    number: usize,
    track: &Track,
    rate: u32,
    playing: bool,
    playable: bool,
) -> Div {
    let title = if track.title.is_empty() {
        format!("Track {}", number + 1)
    } else {
        track.title.clone()
    };
    div()
        .flex()
        .items_center()
        .gap_3()
        .h(px(34.))
        .px(px(10.))
        .relative()
        .group("track")
        .rounded(px(6.))
        .hover(|s| s.bg(t.hover))
        .child(
            div()
                .id(SharedString::from(format!("position-{position}")))
                .w(px(32.))
                .text_color(t.secondary)
                .when(playable, |d| d.group_hover("track", |s| s.opacity(0.)))
                .child(position),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(playing, |d| d.text_color(t.accent))
                .child(title),
        )
        .child(
            div()
                .w(px(36.))
                .flex()
                .justify_end()
                .text_color(t.secondary)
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
                .text_color(t.secondary)
                .child(duration(track.end - track.start, rate)),
        )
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
        .child(icon(glyph, 44., t.tertiary))
        .child(
            div()
                .text_size(t.section)
                .font_weight(FontWeight::BOLD)
                .child(title.to_string()),
        )
        .children(description.map(|d| div().text_color(t.secondary).child(d.to_string())))
        .into_any_element()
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
                        self.message.clone().map(|message| {
                            div().px(px(32.)).pb_2().text_color(t.red).child(message)
                        }),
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
