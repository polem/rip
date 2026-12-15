//! Each system's own look, light or dark as the window is: the Rip desktop design (macOS 15, after the Mac app's
//! Swift views), Windows 11's Fluent layers, GNOME's Adwaita. The accent is Rip's pink everywhere.

use gpui::{
    Hsla, Pixels, TitlebarOptions, WindowAppearance, WindowBackgroundAppearance, point, px, rgb,
    rgba,
};

pub struct Theme {
    pub sidebar: Hsla,
    pub toolbar: Hsla,
    pub content: Hsla,
    /// A grouped form's sections.
    pub group: Hsla,
    /// A chip's, a bordered button's or a missing cover's fill.
    pub fill: Hsla,
    /// The player's display and the side strips: a shade lighter than `fill`.
    pub well: Hsla,
    pub text: Hsla,
    pub secondary: Hsla,
    pub tertiary: Hsla,
    pub separator: Hsla,
    /// The toolbar's and the sidebar's edges, and the player's display.
    pub edge: Hsla,
    pub selection: Hsla,
    pub hover: Hsla,
    pub pressed: Hsla,
    pub green: Hsla,
    pub yellow: Hsla,
    pub orange: Hsla,
    pub red: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub body: Pixels,
    pub small: Pixels,
    /// Buttons: capsules on macOS and GNOME, Fluent's small radius on Windows.
    pub control_radius: Pixels,
    pub group_radius: Pixels,
}

/// (light, dark)
type Pair = (u32, u32);

struct Palette {
    sidebar: Pair,
    toolbar: Pair,
    content: Pair,
    group: Pair,
    fill: Pair,
    well: Pair,
    text: Pair,
    secondary: Pair,
    tertiary: Pair,
    separator: Pair,
    edge: Pair,
    selection: Pair,
    hover: Pair,
    pressed: Pair,
    green: Pair,
    yellow: Pair,
    orange: Pair,
    red: Pair,
}

#[cfg(target_os = "macos")]
const PALETTE: Palette = Palette {
    // Translucent over the window's blur, as a Mac sidebar is.
    sidebar: (0xE8E8EDF0, 0x2A2A2DE6),
    toolbar: (0xF6F6F6F5, 0x2C2C2EF5),
    content: (0xF5F5F7FF, 0x1E1E1EFF),
    group: (0xFFFFFFFF, 0x2C2C2EFF),
    fill: (0x0000000F, 0xFFFFFF17),
    well: (0x00000009, 0xFFFFFF0D),
    text: (0x1D1D1FFF, 0xF5F5F7FF),
    secondary: (0x3C3C4399, 0xEBEBF599),
    tertiary: (0x3C3C434D, 0xEBEBF54D),
    separator: (0x00000014, 0xFFFFFF17),
    edge: (0x0000001A, 0x0000004D),
    selection: (0x00000017, 0xFFFFFF1F),
    hover: (0x0000000B, 0xFFFFFF0F),
    pressed: (0x0000001C, 0xFFFFFF24),
    green: (0x1E9E3AFF, 0x32D74BFF),
    yellow: (0xFFCC00FF, 0xFFD60AFF),
    orange: (0xFF9500FF, 0xFF9F0AFF),
    red: (0xFF3B30FF, 0xFF453AFF),
};

#[cfg(target_os = "windows")]
const PALETTE: Palette = Palette {
    // Fluent's base layer, its content layer and card fill.
    sidebar: (0xF3F3F3FF, 0x202020FF),
    toolbar: (0xF3F3F3FF, 0x202020FF),
    content: (0xF9F9F9FF, 0x272727FF),
    group: (0xFFFFFFFF, 0x2D2D2DFF),
    fill: (0x0000000A, 0xFFFFFF0F),
    well: (0x00000006, 0xFFFFFF0A),
    text: (0x1A1A1AFF, 0xFFFFFFFF),
    secondary: (0x5F5F5FFF, 0xC5C5C5FF),
    tertiary: (0x8A8A8AFF, 0x9A9A9AFF),
    separator: (0xE5E5E5FF, 0x3B3B3BFF),
    edge: (0xE5E5E5FF, 0x1C1C1CFF),
    selection: (0x00000009, 0xFFFFFF0F),
    hover: (0x00000006, 0xFFFFFF0B),
    pressed: (0x0000000F, 0xFFFFFF14),
    green: (0x0F7B0FFF, 0x6CCB5FFF),
    yellow: (0x9D5D00FF, 0xFCE100FF),
    orange: (0xF7630CFF, 0xF7630CFF),
    red: (0xC42B1CFF, 0xFF99A4FF),
};

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const PALETTE: Palette = Palette {
    // libadwaita's sidebar, header bar, window, card and dim-label colours.
    sidebar: (0xEBEBEDFF, 0x2E2E32FF),
    toolbar: (0xFFFFFFFF, 0x2E2E32FF),
    content: (0xFAFAFBFF, 0x222226FF),
    group: (0xFFFFFFFF, 0x343438FF),
    fill: (0x0000060F, 0xFFFFFF14),
    well: (0x00000609, 0xFFFFFF0D),
    text: (0x000006CC, 0xFFFFFFFF),
    secondary: (0x0000068C, 0xFFFFFF8C),
    tertiary: (0x00000659, 0xFFFFFF59),
    separator: (0x0000061F, 0xFFFFFF1A),
    edge: (0x0000061F, 0x0000005C),
    selection: (0x0000061A, 0xFFFFFF1A),
    hover: (0x0000060D, 0xFFFFFF0D),
    pressed: (0x0000061F, 0xFFFFFF24),
    green: (0x26A269FF, 0x8FF0A4FF),
    yellow: (0x9C6E03FF, 0xF8E45CFF),
    orange: (0xC64600FF, 0xFFA348FF),
    red: (0xE01B24FF, 0xFF7B63FF),
};

impl Theme {
    pub fn new(appearance: WindowAppearance) -> Self {
        let dark = matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let pick = |(light, dark_colour): Pair| -> Hsla {
            rgba(if dark { dark_colour } else { light }).into()
        };
        let p = PALETTE;
        Self {
            sidebar: pick(p.sidebar),
            toolbar: pick(p.toolbar),
            content: pick(p.content),
            group: pick(p.group),
            fill: pick(p.fill),
            well: pick(p.well),
            text: pick(p.text),
            secondary: pick(p.secondary),
            tertiary: pick(p.tertiary),
            separator: pick(p.separator),
            edge: pick(p.edge),
            selection: pick(p.selection),
            hover: pick(p.hover),
            pressed: pick(p.pressed),
            green: pick(p.green),
            yellow: pick(p.yellow),
            orange: pick(p.orange),
            red: pick(p.red),
            accent: rgb(0xD81B60).into(),
            accent_hover: rgb(0xC2185B).into(),
            body: px(if cfg!(target_os = "macos") { 13. } else { 14. }),
            small: px(if cfg!(target_os = "macos") { 11. } else { 12. }),
            control_radius: px(if cfg!(target_os = "windows") {
                4.
            } else {
                999.
            }),
            group_radius: px(if cfg!(target_os = "windows") { 8. } else { 10. }),
        }
    }
}

/// The Mac sidebar shows the desktop through a blur, under a titlebar drawn over the window; the others keep their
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
        // Centred on the 52-pt toolbar's line.
        traffic_light_position: cfg!(target_os = "macos").then(|| point(px(18.), px(20.))),
    }
}

/// The traffic lights' room over the sidebar, where the toolbar's line runs.
pub const TOOLBAR_HEIGHT: f32 = 52.;

/// The Camelot wheel's colours, by the analyser's key names, as `Tempo` in `Style.swift`.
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
