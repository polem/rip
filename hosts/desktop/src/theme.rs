//! Each system's own look, light or dark as the window is: macOS' system colours, Windows 11's Fluent layers,
//! GNOME's Adwaita. The accent stays Rip's pink everywhere.

use gpui::{
    Hsla, Pixels, TitlebarOptions, WindowAppearance, WindowBackgroundAppearance, point, px, rgb,
    rgba,
};

pub const ACCENT: u32 = 0xD81B60;

pub struct Theme {
    pub sidebar: Hsla,
    pub content: Hsla,
    pub card: Hsla,
    pub text: Hsla,
    pub secondary: Hsla,
    pub separator: Hsla,
    pub selection: Hsla,
    pub meter: Hsla,
    pub good: Hsla,
    pub hot: Hsla,
    pub accent: Hsla,
    pub text_size: Pixels,
    /// Buttons: capsules on macOS and GNOME's suggested actions, Fluent's small radius on Windows.
    pub control_radius: Pixels,
    pub card_radius: Pixels,
    /// Room left above the sidebar for the traffic lights, where the titlebar is drawn over.
    pub titlebar_inset: Pixels,
}

/// (light, dark)
struct Palette {
    sidebar: (u32, u32),
    content: (u32, u32),
    card: (u32, u32),
    text: (u32, u32),
    secondary: (u32, u32),
    separator: (u32, u32),
    selection: (u32, u32),
    meter: (u32, u32),
    good: (u32, u32),
    hot: (u32, u32),
}

#[cfg(target_os = "macos")]
const PALETTE: Palette = Palette {
    // Translucent over the window's blur, as a Mac sidebar is.
    sidebar: (0xF2F2F7B8, 0x1C1C1EA6),
    content: (0xF2F2F7FF, 0x000000FF),
    card: (0xFFFFFFFF, 0x1C1C1EFF),
    text: (0x1C1C1EFF, 0xFFFFFFFF),
    secondary: (0x8E8E93FF, 0x98989DFF),
    separator: (0xE5E5EAFF, 0x38383AFF),
    selection: (0x0000001A, 0xFFFFFF1F),
    meter: (0xE5E5EAFF, 0x3A3A3CFF),
    good: (0x34C759FF, 0x30D158FF),
    hot: (0xFF3B30FF, 0xFF453AFF),
};

#[cfg(target_os = "windows")]
const PALETTE: Palette = Palette {
    // Fluent's base layer, then its content layer and card fill.
    sidebar: (0xF3F3F3FF, 0x202020FF),
    content: (0xF9F9F9FF, 0x272727FF),
    card: (0xFFFFFFFF, 0x2D2D2DFF),
    text: (0x1A1A1AFF, 0xFFFFFFFF),
    secondary: (0x5F5F5FFF, 0xC5C5C5FF),
    separator: (0xE5E5E5FF, 0x3B3B3BFF),
    selection: (0x0000000F, 0xFFFFFF0F),
    meter: (0xD9D9D9FF, 0x454545FF),
    good: (0x0F7B0FFF, 0x6CCB5FFF),
    hot: (0xC42B1CFF, 0xFF99A4FF),
};

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const PALETTE: Palette = Palette {
    // libadwaita's sidebar, window and card colours.
    sidebar: (0xEBEBEDFF, 0x2E2E32FF),
    content: (0xFAFAFBFF, 0x222226FF),
    card: (0xFFFFFFFF, 0x36363AFF),
    text: (0x1F1F23FF, 0xFFFFFFFF),
    secondary: (0x77767BFF, 0x9A9996FF),
    separator: (0xE0E0E2FF, 0x3D3D42FF),
    selection: (0x00000614, 0xFFFFFF1A),
    meter: (0xDEDDDAFF, 0x4A4A4FFF),
    good: (0x26A269FF, 0x8FF0A4FF),
    hot: (0xE01B24FF, 0xFF7B63FF),
};

impl Theme {
    pub fn new(appearance: WindowAppearance) -> Self {
        let dark = matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let pick = |(light, dark_colour): (u32, u32)| -> Hsla {
            rgba(if dark { dark_colour } else { light }).into()
        };
        let p = PALETTE;
        Self {
            sidebar: pick(p.sidebar),
            content: pick(p.content),
            card: pick(p.card),
            text: pick(p.text),
            secondary: pick(p.secondary),
            separator: pick(p.separator),
            selection: pick(p.selection),
            meter: pick(p.meter),
            good: pick(p.good),
            hot: pick(p.hot),
            accent: rgb(ACCENT).into(),
            text_size: px(if cfg!(target_os = "macos") { 13. } else { 14. }),
            control_radius: px(if cfg!(target_os = "windows") {
                4.
            } else {
                999.
            }),
            card_radius: px(if cfg!(target_os = "windows") { 8. } else { 12. }),
            titlebar_inset: px(if cfg!(target_os = "macos") { 40. } else { 0. }),
        }
    }
}

/// The Mac sidebar shows the desktop through a blur, under a titlebar drawn over the content; the others keep their
/// own titlebar and an opaque window.
pub fn window_background() -> WindowBackgroundAppearance {
    if cfg!(target_os = "macos") {
        WindowBackgroundAppearance::Blurred
    } else {
        WindowBackgroundAppearance::Opaque
    }
}

pub fn titlebar() -> TitlebarOptions {
    TitlebarOptions {
        title: Some("Rip".into()),
        appears_transparent: cfg!(target_os = "macos"),
        traffic_light_position: cfg!(target_os = "macos").then(|| point(px(14.), px(14.))),
    }
}

/// The Camelot wheel's colours, by the analyser's key names, as the native apps show a track's key.
pub fn camelot(key: &str) -> u32 {
    match key {
        "G#m" => 0x56F1DA,
        "B" => 0x01EDCA,
        "D#m" => 0x7DF2AA,
        "F#" => 0x3CEE81,
        "A#m" => 0xAEF589,
        "C#" => 0x86F24F,
        "Fm" => 0xE8DAA1,
        "G#" => 0xDFCA73,
        "Cm" => 0xFDBFA7,
        "D#" => 0xFFA07C,
        "Gm" => 0xFDAFB7,
        "A#" => 0xFF8C92,
        "Dm" => 0xFDAACC,
        "F" => 0xFF7AB4,
        "Am" => 0xF2ABE4,
        "C" => 0xEE82D9,
        "Em" => 0xDDB4FD,
        "G" => 0xCE8FFF,
        "Bm" => 0xBED0FC,
        "D" => 0x9FB6FF,
        "F#m" => 0xA9E1FC,
        "A" => 0x7FD3FF,
        "C#m" => 0x8EEEF0,
        "E" => 0x57E8EB,
        _ => 0xD1D1D6,
    }
}
