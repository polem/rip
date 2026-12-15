#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fmt::Display;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use capture_cpal::Cpal;
use catalog_discogs::Discogs;
use catalog_musicbrainz::MusicBrainz;
use fingerprints_acoustid::AcoustId;
use gpui::{
    App, Bounds, ClickEvent, Context, SharedString, Stateful, Window, WindowBounds, WindowOptions,
    div, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use rip_core::album::{exported_artist, exported_title, side_name, track_position};
use rip_core::ports::{Catalog, Fingerprints, Input};
use rip_core::{Album, ExportProgress, Ripper, Status};
use store_files::Files;

const ACCENT: u32 = 0x3b82f6;
const OFF: u32 = 0x3f3f46;
const PANEL: u32 = 0x27272a;
const MUTED: u32 = 0xa1a1aa;

enum Phase {
    Idle,
    Recording(Status),
    Splitting,
    Exporting(Option<ExportProgress>),
}

struct Rip {
    ripper: Arc<Ripper>,
    albums: Vec<Album>,
    selected: Option<String>,
    inputs: Vec<Input>,
    input: usize,
    phase: Phase,
    message: Option<SharedString>,
}

/// GitHub Actions passes an unset secret as an empty string.
fn key(value: Option<&'static str>) -> Option<&'static str> {
    value.filter(|k| !k.is_empty())
}

/// On the Mac app's library, `~/Music/Rip`, so both apps share it.
fn ripper() -> Result<Ripper> {
    let library = dirs::audio_dir().context("no music folder")?.join("Rip");
    let folder = |name| library.join(name).to_string_lossy().into_owned();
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
    let store = Files::new(folder("Takes"), folder("Music"));
    Ok(
        Ripper::new(Arc::new(Cpal), Arc::new(store), catalogs, fingerprints)?
            .with_playback(Arc::new(Cpal))
            .with_collection(discogs),
    )
}

impl Rip {
    fn new(ripper: Ripper) -> Self {
        let mut rip = Self {
            ripper: Arc::new(ripper),
            albums: Vec::new(),
            selected: None,
            inputs: Vec::new(),
            input: 0,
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
                self.input = self.input.min(inputs.len().saturating_sub(1));
                self.inputs = inputs;
            }
            Err(e) => self.say(e),
        }
    }

    /// Follows the recording or the export until the phase goes back to idle.
    fn watch(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                match this.update(cx, |rip, cx| rip.poll(cx)) {
                    Ok(true) => {}
                    _ => return,
                }
            }
        })
        .detach();
    }

    fn poll(&mut self, cx: &mut Context<Self>) -> bool {
        match &mut self.phase {
            Phase::Recording(status) => {
                *status = self.ripper.status();
                if !status.recording {
                    self.stop(cx);
                }
            }
            Phase::Exporting(progress) => {
                if let Some(album) = &self.selected {
                    *progress = self.ripper.export_progress(album);
                }
            }
            Phase::Idle | Phase::Splitting => return false,
        }
        cx.notify();
        true
    }

    fn album(&self) -> Option<&Album> {
        self.albums
            .iter()
            .find(|a| Some(&a.id) == self.selected.as_ref())
    }

    fn create_album(&mut self, cx: &mut Context<Self>) {
        match self.ripper.create_album() {
            Ok(album) => {
                self.selected = Some(album.id);
                self.reload();
            }
            Err(e) => self.say(e),
        }
        cx.notify();
    }

    fn record(&mut self, cx: &mut Context<Self>) {
        let Some(album) = self.selected.clone() else {
            return;
        };
        self.message = None;
        self.reload_inputs();
        let input = self.inputs.get(self.input).map(|i| i.id.as_str());
        match self.ripper.start(&album, input, 0) {
            Ok(()) => {
                self.phase = Phase::Recording(self.ripper.status());
                self.watch(cx);
            }
            Err(e) => self.say(e),
        }
        cx.notify();
    }

    /// Splitting the side runs off the main thread.
    fn stop(&mut self, cx: &mut Context<Self>) {
        self.phase = Phase::Splitting;
        let ripper = self.ripper.clone();
        cx.spawn(async move |this, cx| {
            let stopped = cx
                .background_executor()
                .spawn(async move { ripper.stop() })
                .await;
            this.update(cx, |rip, cx| {
                rip.phase = Phase::Idle;
                if let Err(e) = stopped {
                    rip.say(e);
                }
                rip.reload();
                cx.notify();
            })
        })
        .detach();
        cx.notify();
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let Some(album) = self.selected.clone() else {
            return;
        };
        self.message = None;
        self.phase = Phase::Exporting(None);
        self.watch(cx);
        let ripper = self.ripper.clone();
        cx.spawn(async move |this, cx| {
            let exported = cx
                .background_executor()
                .spawn(async move { ripper.export(&album) })
                .await;
            this.update(cx, |rip, cx| {
                rip.phase = Phase::Idle;
                match exported {
                    Ok(tracks) => rip.say(format!("Exported {} tracks", tracks.len())),
                    Err(e) => rip.say(e),
                }
                rip.reload();
                cx.notify();
            })
        })
        .detach();
        cx.notify();
    }
}

/// Clickable only when `enabled`.
fn button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_md()
        .bg(rgb(if enabled { ACCENT } else { OFF }))
        .text_color(rgb(0xffffff))
        .child(label.into())
        .when(enabled, |b| b.on_click(on_click))
}

fn meter(db: f32) -> impl IntoElement {
    let fill = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    div().w_full().h_2().rounded_sm().bg(rgb(PANEL)).child(
        div()
            .h_full()
            .rounded_sm()
            .w(gpui::relative(fill))
            .bg(rgb(if db > -3.0 { 0xef4444 } else { 0x22c55e })),
    )
}

fn title(album: &Album) -> String {
    format!(
        "{} – {}",
        exported_artist(&album.artist),
        exported_title(&album.title)
    )
}

fn duration(frames: u64, rate: u32) -> String {
    let seconds = (frames as f64 / f64::from(rate.max(1))).round() as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn tracks(album: &Album) -> impl IntoElement {
    div()
        .id("tracks")
        .flex()
        .flex_col()
        .gap_1()
        .overflow_y_scroll()
        .children(album.sides.iter().enumerate().flat_map(|(s, side)| {
            let heading = div()
                .mt_2()
                .text_color(rgb(MUTED))
                .child(format!("Side {}", side_name(s)));
            let rows = side.tracks.iter().enumerate().map(move |(t, track)| {
                div()
                    .flex()
                    .gap_3()
                    .child(track_position(s, t, side.tracks.len()))
                    .child(if track.title.is_empty() {
                        "—".to_string()
                    } else {
                        track.title.clone()
                    })
                    .child(
                        div()
                            .text_color(rgb(MUTED))
                            .child(duration(track.end - track.start, side.rate)),
                    )
            });
            std::iter::once(heading).chain(rows)
        }))
}

impl Render for Rip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let idle = matches!(self.phase, Phase::Idle);

        let albums = div()
            .id("albums")
            .flex()
            .flex_col()
            .w(px(260.))
            .h_full()
            .p_2()
            .gap_1()
            .bg(rgb(0x18181b))
            .overflow_y_scroll()
            .child(button(
                "new-album",
                "New album",
                idle,
                cx.listener(|rip, _, _, cx| rip.create_album(cx)),
            ))
            .children(self.albums.iter().enumerate().map(|(i, album)| {
                let id = album.id.clone();
                div()
                    .id(("album", i))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .when(Some(&album.id) == self.selected.as_ref(), |d| {
                        d.bg(rgb(PANEL))
                    })
                    .child(title(album))
                    .when(idle, |d| {
                        d.on_click(cx.listener(move |rip, _, _, cx| {
                            rip.selected = Some(id.clone());
                            cx.notify();
                        }))
                    })
            }));

        let inputs = div()
            .flex()
            .gap_1()
            .flex_wrap()
            .children(self.inputs.iter().enumerate().map(|(i, input)| {
                div()
                    .id(("input", i))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(if i == self.input { ACCENT } else { OFF }))
                    .child(input.name.clone())
                    .when(idle, |d| {
                        d.on_click(cx.listener(move |rip, _, _, cx| {
                            rip.input = i;
                            cx.notify();
                        }))
                    })
            }));

        let detail = div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .p_4()
            .gap_3()
            .child(inputs);
        let detail = match self.album() {
            None => detail.child("Pick or create an album"),
            Some(album) => {
                let exportable = idle && album.sides.iter().any(|s| !s.tracks.is_empty());
                let record = match self.phase {
                    Phase::Recording(_) => button(
                        "stop",
                        "Stop",
                        true,
                        cx.listener(|rip, _, _, cx| rip.stop(cx)),
                    ),
                    _ => button(
                        "record",
                        "Record a side",
                        idle,
                        cx.listener(|rip, _, _, cx| rip.record(cx)),
                    ),
                };
                detail
                    .child(div().text_xl().child(title(album)))
                    .child(div().flex().gap_2().child(record).child(button(
                        "export",
                        "Export",
                        exportable,
                        cx.listener(|rip, _, _, cx| rip.export(cx)),
                    )))
                    .map(|d| match &self.phase {
                        Phase::Idle => d,
                        Phase::Recording(status) => d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(duration(status.frames, status.rate))
                                .child(meter(status.left_db))
                                .child(meter(status.right_db)),
                        ),
                        Phase::Splitting => d.child("Splitting the side…"),
                        Phase::Exporting(progress) => {
                            let done = progress.as_ref().map_or(0.0, |p| {
                                p.tracks.iter().sum::<f32>() / p.tracks.len().max(1) as f32
                            });
                            d.child(format!("Exporting… {:.0}%", done * 100.0))
                        }
                    })
                    .child(tracks(album))
            }
        };

        div()
            .flex()
            .size_full()
            .bg(rgb(0x09090b))
            .text_color(rgb(0xfafafa))
            .text_sm()
            .child(albums)
            .child(detail.when_some(self.message.clone(), |d, message| {
                d.child(div().text_color(rgb(MUTED)).child(message))
            }))
    }
}

fn main() {
    application().run(|cx: &mut App| {
        let ripper = match ripper() {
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
        let bounds = Bounds::centered(None, size(px(900.), px(600.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| cx.new(|_| Rip::new(ripper)),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
