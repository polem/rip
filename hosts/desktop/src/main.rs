use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use capture_cpal::Cpal;
use catalog_discogs::Discogs;
use catalog_musicbrainz::MusicBrainz;
use fingerprints_acoustid::AcoustId;
use gpui::{
    App, Bounds, Context, Hsla, SharedString, Window, WindowBounds, WindowOptions, div, prelude::*,
    px, rgb, size,
};
use gpui_platform::application;
use rip_core::album::{side_name, track_position};
use rip_core::ports::{Catalog, Fingerprints, Input};
use rip_core::{Album, ExportProgress, Ripper, Status};
use store_files::Files;

struct Rip {
    ripper: Arc<Ripper>,
    albums: Vec<Album>,
    selected: Option<String>,
    inputs: Vec<Input>,
    input: usize,
    recording: Option<Status>,
    exporting: Option<ExportProgress>,
    busy: bool,
    message: Option<SharedString>,
}

/// The Mac app's library, `~/Music/Rip`, so both apps share it.
fn library() -> Result<PathBuf> {
    Ok(dirs::audio_dir().context("no music folder")?.join("Rip"))
}

fn ripper() -> Result<Ripper> {
    let library = library()?;
    let discogs = Arc::new(
        match (
            option_env!("DISCOGS_CONSUMER_KEY").filter(|k| !k.is_empty()),
            option_env!("DISCOGS_CONSUMER_SECRET").filter(|k| !k.is_empty()),
        ) {
            (Some(key), Some(secret)) => Discogs::with_consumer(key, secret),
            _ => Discogs::anonymous(),
        },
    );
    let catalogs: Vec<Arc<dyn Catalog>> = vec![discogs.clone(), Arc::new(MusicBrainz::new())];
    let fingerprints = option_env!("ACOUSTID_CLIENT")
        .filter(|k| !k.is_empty())
        .map(|key| Arc::new(AcoustId::new(key.to_string())) as Arc<dyn Fingerprints>);
    let store = Files::new(
        library.join("Takes").to_string_lossy().into_owned(),
        library.join("Music").to_string_lossy().into_owned(),
    );
    Ok(
        Ripper::new(Arc::new(Cpal), Arc::new(store), catalogs, fingerprints)?
            .with_playback(Arc::new(Cpal))
            .with_collection(discogs),
    )
}

impl Rip {
    fn new(ripper: Ripper, cx: &mut Context<Self>) -> Self {
        let mut rip = Self {
            ripper: Arc::new(ripper),
            albums: Vec::new(),
            selected: None,
            inputs: Vec::new(),
            input: 0,
            recording: None,
            exporting: None,
            busy: false,
            message: None,
        };
        rip.inputs = rip.ripper.inputs().unwrap_or_else(|e| {
            rip.message = Some(e.to_string().into());
            Vec::new()
        });
        rip.reload();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if this.update(cx, |rip, cx| rip.poll(cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        rip
    }

    fn reload(&mut self) {
        match self.ripper.albums() {
            Ok(albums) => self.albums = albums,
            Err(e) => self.message = Some(e.to_string().into()),
        }
    }

    fn poll(&mut self, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            let status = self.ripper.status();
            if !status.recording && status.stop_reason.is_some() {
                self.stop(cx);
            }
            self.recording = Some(status);
            cx.notify();
        }
        if self.exporting.is_some()
            && let Some(album) = &self.selected
        {
            self.exporting = Some(
                self.ripper
                    .export_progress(album)
                    .unwrap_or(ExportProgress {
                        tracks: Vec::new(),
                        seconds_left: None,
                    }),
            );
            cx.notify();
        }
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
            Err(e) => self.message = Some(e.to_string().into()),
        }
        cx.notify();
    }

    fn record(&mut self, cx: &mut Context<Self>) {
        let Some(album) = self.selected.clone() else {
            return;
        };
        let input = self.inputs.get(self.input).map(|i| i.id.as_str());
        match self.ripper.start(&album, input, 0) {
            Ok(()) => self.recording = Some(self.ripper.status()),
            Err(e) => self.message = Some(e.to_string().into()),
        }
        cx.notify();
    }

    /// Splitting the side runs off the main thread.
    fn stop(&mut self, cx: &mut Context<Self>) {
        self.recording = None;
        self.busy = true;
        let ripper = self.ripper.clone();
        cx.spawn(async move |this, cx| {
            let stopped = cx
                .background_executor()
                .spawn(async move { ripper.stop() })
                .await;
            this.update(cx, |rip, cx| {
                rip.busy = false;
                if let Err(e) = stopped {
                    rip.message = Some(e.to_string().into());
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
        self.exporting = Some(ExportProgress {
            tracks: Vec::new(),
            seconds_left: None,
        });
        let ripper = self.ripper.clone();
        cx.spawn(async move |this, cx| {
            let exported = cx
                .background_executor()
                .spawn(async move { ripper.export(&album) })
                .await;
            this.update(cx, |rip, cx| {
                rip.exporting = None;
                rip.message = Some(match exported {
                    Ok(tracks) => format!("Exported {} tracks", tracks.len()).into(),
                    Err(e) => e.to_string().into(),
                });
                rip.reload();
                cx.notify();
            })
        })
        .detach();
        cx.notify();
    }
}

fn button(
    id: &'static str,
    label: impl Into<SharedString>,
    enabled: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_md()
        .bg(rgb(if enabled { 0x3b82f6 } else { 0x3f3f46 }))
        .text_color(rgb(0xffffff))
        .child(label.into())
}

fn meter(db: f32) -> impl IntoElement {
    let fill = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    let colour: Hsla = if db > -3.0 {
        rgb(0xef4444)
    } else {
        rgb(0x22c55e)
    }
    .into();
    div().w_full().h_2().rounded_sm().bg(rgb(0x27272a)).child(
        div()
            .h_full()
            .rounded_sm()
            .w(gpui::relative(fill))
            .bg(colour),
    )
}

fn title(album: &Album) -> String {
    match (album.artist.is_empty(), album.title.is_empty()) {
        (true, true) => "Untitled".into(),
        (false, true) => album.artist.clone(),
        (true, false) => album.title.clone(),
        (false, false) => format!("{} – {}", album.artist, album.title),
    }
}

fn duration(frames: u64, rate: u32) -> String {
    let seconds = frames / u64::from(rate.max(1));
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

impl Render for Rip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let idle = self.recording.is_none() && self.exporting.is_none() && !self.busy;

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
            .child(button("new-album", "New album", idle).when(idle, |b| {
                b.on_click(cx.listener(|rip, _, _, cx| rip.create_album(cx)))
            }))
            .children(self.albums.iter().enumerate().map(|(i, album)| {
                let id = album.id.clone();
                let selected = Some(&album.id) == self.selected.as_ref();
                div()
                    .id(("album", i))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .when(selected, |d| d.bg(rgb(0x27272a)))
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
                    .border_color(rgb(if i == self.input { 0x3b82f6 } else { 0x3f3f46 }))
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
        let detail =
            match self.album() {
                None => detail.child("Pick or create an album"),
                Some(album) => {
                    let recording = self.recording.is_some();
                    let has_tracks = album.sides.iter().any(|s| !s.tracks.is_empty());
                    let mut detail = detail.child(div().text_xl().child(title(album))).child(
                        div()
                            .flex()
                            .gap_2()
                            .child(if recording {
                                button("stop", "Stop", true)
                                    .on_click(cx.listener(|rip, _, _, cx| rip.stop(cx)))
                            } else {
                                button("record", "Record a side", idle).when(idle, |b| {
                                    b.on_click(cx.listener(|rip, _, _, cx| rip.record(cx)))
                                })
                            })
                            .child(
                                button("export", "Export", idle && has_tracks)
                                    .when(idle && has_tracks, |b| {
                                        b.on_click(cx.listener(|rip, _, _, cx| rip.export(cx)))
                                    }),
                            ),
                    );
                    if let Some(status) = &self.recording {
                        detail = detail.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(duration(status.frames, status.rate))
                                .child(meter(status.left_db))
                                .child(meter(status.right_db)),
                        );
                    }
                    if self.busy {
                        detail = detail.child("Splitting the side…");
                    }
                    if let Some(progress) = &self.exporting {
                        let done = progress.tracks.iter().sum::<f32>()
                            / progress.tracks.len().max(1) as f32;
                        detail = detail.child(format!("Exporting… {:.0}%", done * 100.0));
                    }
                    detail.child(
                        div()
                            .id("tracks")
                            .flex()
                            .flex_col()
                            .gap_1()
                            .overflow_y_scroll()
                            .children(album.sides.iter().enumerate().flat_map(|(s, side)| {
                                std::iter::once(
                                    div()
                                        .mt_2()
                                        .text_color(rgb(0xa1a1aa))
                                        .child(format!("Side {}", side_name(s))),
                                )
                                .chain(
                                    side.tracks.iter().enumerate().map(move |(t, track)| {
                                        div()
                                            .flex()
                                            .gap_3()
                                            .child(track_position(s, t, side.tracks.len()))
                                            .child(if track.title.is_empty() {
                                                "—".to_string()
                                            } else {
                                                track.title.clone()
                                            })
                                            .child(div().text_color(rgb(0xa1a1aa)).child(duration(
                                                track.end - track.start,
                                                side.rate,
                                            )))
                                    }),
                                )
                            })),
                    )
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
                d.child(div().text_color(rgb(0xa1a1aa)).child(message))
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
            |_, cx| cx.new(|cx| Rip::new(ripper, cx)),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
