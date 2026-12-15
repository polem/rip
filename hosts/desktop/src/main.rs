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
    AnyElement, App, Bounds, ClickEvent, Context, Div, ElementId, FontWeight, Hsla, SharedString,
    Stateful, Window, WindowBounds, WindowOptions, div, linear_color_stop, linear_gradient,
    prelude::*, px, relative, rgb, size,
};
use gpui_platform::application;
use rip_core::album::{exported_artist, exported_title, side_name, track_position};
use rip_core::ports::{Catalog, Fingerprints, Input};
use rip_core::{Album, ExportProgress, LevelAdvice, Ripper, Status, Track};
use store_files::Files;

mod theme;

use theme::Theme;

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

/// A primary action is filled with the accent, others sit on the card; clickable only when `enabled`.
fn button(
    t: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    primary: bool,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (bg, fg) = if primary {
        (t.accent, gpui::white())
    } else {
        (t.card, t.text)
    };
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .h(px(32.))
        .px_4()
        .rounded(t.control_radius)
        .bg(bg)
        .text_color(fg)
        .font_weight(FontWeight::SEMIBOLD)
        .when(!primary, |b| b.border_1().border_color(t.separator))
        .when(!enabled, |b| b.opacity(0.4))
        .when(enabled, |b| {
            b.cursor_pointer()
                .hover(|s| s.opacity(0.85))
                .on_click(on_click)
        })
        .child(label.into())
}

/// The sleeve's place: Rip's gradient until covers are shown.
fn art(size: f32) -> Div {
    div()
        .size(px(size))
        .flex_none()
        .rounded(px(size * 0.2))
        .bg(linear_gradient(
            150.,
            linear_color_stop(rgb(0xE04A7A), 0.),
            linear_color_stop(rgb(0x3A3A3C), 1.),
        ))
}

/// A 64-pt row: artwork, title over subtitle, and what trails them, as the native apps list songs.
fn row(
    t: &Theme,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    trailing: Option<AnyElement>,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .h(px(64.))
        .child(art(48.))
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
                        .text_color(t.secondary)
                        .text_size(t.text_size * 0.92)
                        .child(subtitle.into()),
                ),
        )
        .children(trailing)
}

/// A track's tempo and its key on the Camelot wheel's colour.
fn tempo(t: &Theme, track: &Track) -> Option<AnyElement> {
    if track.bpm.is_none() && track.key.is_none() {
        return None;
    }
    Some(
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_color(t.secondary)
            .whitespace_nowrap()
            .children(track.bpm.map(|bpm| format!("{} BPM", bpm.round())))
            .children(track.key.as_ref().filter(|k| !k.is_empty()).map(|key| {
                div()
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(6.))
                    .bg(rgb(theme::camelot(key)))
                    .text_color(rgb(0x1C1C1E))
                    .font_weight(FontWeight::BOLD)
                    .child(key.clone())
            }))
            .into_any_element(),
    )
}

fn card(t: &Theme) -> Div {
    div()
        .bg(t.card)
        .rounded(t.card_radius)
        .border_1()
        .border_color(t.separator)
}

fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(20.))
        .font_weight(FontWeight::BOLD)
        .child(text.into())
}

fn meter(t: &Theme, channel: &'static str, db: f32) -> Div {
    let fill = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    let colour: Hsla = if db > -3.0 { t.hot } else { t.good };
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(px(12.))
                .font_weight(FontWeight::BOLD)
                .text_color(t.secondary)
                .child(channel),
        )
        .child(
            div()
                .flex_1()
                .h(px(6.))
                .rounded(px(3.))
                .bg(t.meter)
                .child(div().h_full().rounded(px(3.)).w(relative(fill)).bg(colour)),
        )
        .child(
            div()
                .w(px(32.))
                .text_color(t.secondary)
                .child(format!("{:.0}", db.max(-60.))),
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

fn recording(t: &Theme, status: &Status) -> Div {
    let advice = status.level_advice.as_ref().map(|advice| match advice {
        LevelAdvice::Hot => ("Too hot: turn the input down", t.hot),
        LevelAdvice::Good => ("Good level", t.good),
        LevelAdvice::Low => ("Low level: turn the input up", t.secondary),
    });
    card(t)
        .p_4()
        .flex()
        .flex_col()
        .gap_4()
        .child(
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
                        .text_color(t.secondary)
                        .child(format!("{} kHz · 24-bit", status.rate / 1000)),
                ),
        )
        .child(meter(t, "L", status.left_db))
        .child(meter(t, "R", status.right_db))
        .children(advice.map(|(text, colour)| {
            div()
                .text_color(colour)
                .font_weight(FontWeight::SEMIBOLD)
                .child(text)
        }))
}

fn tracks(t: &Theme, album: &Album) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .children(album.sides.iter().enumerate().map(|(s, side)| {
            let count = side.tracks.len();
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(heading(format!("Side {}", side_name(s))))
                .child(
                    card(t)
                        .px_4()
                        .children(side.tracks.iter().enumerate().map(|(i, track)| {
                            let title = if track.title.is_empty() {
                                "Untitled".to_string()
                            } else {
                                track.title.clone()
                            };
                            let subtitle = format!(
                                "{} · {}",
                                track_position(s, i, count),
                                duration(track.end - track.start, side.rate)
                            );
                            row(t, title, subtitle, tempo(t, track))
                                .when(i + 1 < count, |r| r.border_b_1().border_color(t.separator))
                        })),
                )
        }))
}

impl Render for Rip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::new(window.appearance());
        let idle = matches!(self.phase, Phase::Idle);

        let albums = div()
            .id("albums")
            .flex()
            .flex_col()
            .w(px(300.))
            .h_full()
            .flex_none()
            .pt(t.titlebar_inset)
            .px_3()
            .pb_3()
            .gap_1()
            .bg(t.sidebar)
            .border_r_1()
            .border_color(t.separator)
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .py_2()
                    .child(heading("Library"))
                    .child(button(
                        &t,
                        "new-album",
                        "New album",
                        true,
                        idle,
                        cx.listener(|rip, _, _, cx| rip.create_album(cx)),
                    )),
            )
            .children(self.albums.iter().enumerate().map(|(i, album)| {
                let id = album.id.clone();
                let tracks: usize = album.sides.iter().map(|s| s.tracks.len()).sum();
                let subtitle = match (album.year.is_empty(), tracks) {
                    (true, n) => format!("{n} tracks"),
                    (false, n) => format!("{} · {n} tracks", album.year),
                };
                div()
                    .id(("album", i))
                    .px_2()
                    .rounded(px(8.))
                    .when(Some(&album.id) == self.selected.as_ref(), |d| {
                        d.bg(t.selection)
                    })
                    .child(row(&t, title(album), subtitle, None))
                    .when(idle, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(t.selection))
                            .on_click(cx.listener(move |rip, _, _, cx| {
                                rip.selected = Some(id.clone());
                                cx.notify();
                            }))
                    })
            }));

        let inputs = div()
            .flex()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(div().text_color(t.secondary).child("Input"))
            .children(self.inputs.iter().enumerate().map(|(i, input)| {
                let chosen = i == self.input;
                div()
                    .id(("input", i))
                    .px_3()
                    .py_1()
                    .rounded(t.control_radius)
                    .border_1()
                    .border_color(if chosen { t.accent } else { t.separator })
                    .when(chosen, |d| d.text_color(t.accent))
                    .child(input.name.clone())
                    .when(idle, |d| {
                        d.cursor_pointer()
                            .on_click(cx.listener(move |rip, _, _, cx| {
                                rip.input = i;
                                cx.notify();
                            }))
                    })
            }));

        let detail = div()
            .id("detail")
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .pt(t.titlebar_inset.max(px(24.)))
            .px_6()
            .pb_6()
            .gap_5()
            .bg(t.content)
            .overflow_y_scroll();
        let detail = match self.album() {
            None => detail.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(t.secondary)
                    .child("Pick a record, or start a new one"),
            ),
            Some(album) => {
                let exportable = idle && album.sides.iter().any(|s| !s.tracks.is_empty());
                let record = match self.phase {
                    Phase::Recording(_) => button(
                        &t,
                        "stop",
                        "■  Stop",
                        true,
                        true,
                        cx.listener(|rip, _, _, cx| rip.stop(cx)),
                    ),
                    _ => button(
                        &t,
                        "record",
                        "●  Record a side",
                        true,
                        idle,
                        cx.listener(|rip, _, _, cx| rip.record(cx)),
                    ),
                };
                let sides = album.sides.len();
                detail
                    .child(
                        div().flex().gap_5().items_end().child(art(140.)).child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(26.))
                                        .font_weight(FontWeight::BOLD)
                                        .child(exported_title(&album.title).to_string()),
                                )
                                .child(div().text_color(t.secondary).child(format!(
                                    "{} · {sides} side{}",
                                    exported_artist(&album.artist),
                                    if sides == 1 { "" } else { "s" }
                                )))
                                .child(div().flex().gap_2().pt_2().child(record).child(button(
                                    &t,
                                    "export",
                                    "Export",
                                    false,
                                    exportable,
                                    cx.listener(|rip, _, _, cx| rip.export(cx)),
                                ))),
                        ),
                    )
                    .child(inputs)
                    .map(|d| match &self.phase {
                        Phase::Idle => d,
                        Phase::Recording(status) => d.child(recording(&t, status)),
                        Phase::Splitting => {
                            d.child(div().text_color(t.secondary).child("Splitting the side…"))
                        }
                        Phase::Exporting(progress) => {
                            let done = progress.as_ref().map_or(0.0, |p| {
                                p.tracks.iter().sum::<f32>() / p.tracks.len().max(1) as f32
                            });
                            d.child(
                                div()
                                    .text_color(t.secondary)
                                    .child(format!("Exporting… {:.0}%", done * 100.0)),
                            )
                        }
                    })
                    .child(tracks(&t, album))
            }
        };

        div()
            .flex()
            .size_full()
            .text_size(t.text_size)
            .text_color(t.text)
            .child(albums)
            .child(detail.when_some(self.message.clone(), |d, message| {
                d.child(div().text_color(t.secondary).child(message))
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
        let bounds = Bounds::centered(None, size(px(1080.), px(720.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(theme::titlebar()),
                window_background: theme::window_background(),
                ..Default::default()
            },
            |window, cx| {
                cx.new(|cx| {
                    cx.observe_window_appearance(window, |_, _, cx| cx.notify())
                        .detach();
                    Rip::new(ripper)
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
