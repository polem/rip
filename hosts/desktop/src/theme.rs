//! Each system's own look, light or dark as the window is: the Mac app's colours (`ios/Rip/Style.swift`, the
//! system's), Windows 11's Fluent layers, GNOME's Adwaita. The accent is Rip's pink everywhere, as the apps' AccentColor.

use gpui::{
    Hsla, Pixels, TitlebarOptions, WindowAppearance, WindowBackgroundAppearance, point, px, rgb,
    rgba,
};

pub struct Theme {
    pub sidebar: Hsla,
    pub content: Hsla,
    /// A grouped form's sections.
    pub group: Hsla,
    /// A chip's or a missing cover's fill.
    pub fill: Hsla,
    pub bar: Hsla,
    pub text: Hsla,
    pub secondary: Hsla,
    pub tertiary: Hsla,
    pub separator: Hsla,
    pub selection: Hsla,
    pub hover: Hsla,
    pub green: Hsla,
    pub yellow: Hsla,
    pub orange: Hsla,
    pub red: Hsla,
    pub accent: Hsla,
    pub body: Pixels,
    pub small: Pixels,
    pub section: Pixels,
    pub subtitle: Pixels,
    pub large: Pixels,
    /// Buttons: capsules on macOS and GNOME, Fluent's small radius on Windows.
    pub control_radius: Pixels,
    pub group_radius: Pixels,
    /// Room above the sidebar for the traffic lights, where the titlebar is drawn over the window.
    pub titlebar_inset: Pixels,
}

/// (light, dark)
type Pair = (u32, u32);

struct Palette {
    sidebar: Pair,
    content: Pair,
    group: Pair,
    fill: Pair,
    bar: Pair,
    text: Pair,
    secondary: Pair,
    tertiary: Pair,
    separator: Pair,
    selection: Pair,
    hover: Pair,
    green: Pair,
    yellow: Pair,
    orange: Pair,
    red: Pair,
}

/// body, small, section, subtitle, large
type Scale = [f32; 5];

#[cfg(target_os = "macos")]
const PALETTE: Palette = Palette {
    // Translucent over the window's blur, as a Mac sidebar is.
    sidebar: (0xE8E8EDB3, 0x2828289E),
    content: (0xECECECFF, 0x1E1E1EFF),
    group: (0xFFFFFF99, 0xFFFFFF0D),
    fill: (0x0000000D, 0xFFFFFF1A),
    bar: (0xF6F6F6FF, 0x2A2A2AFF),
    text: (0x000000D9, 0xFFFFFFD9),
    secondary: (0x00000080, 0xFFFFFF8C),
    tertiary: (0x00000042, 0xFFFFFF40),
    separator: (0x0000001A, 0xFFFFFF1A),
    selection: (0x0000001A, 0xFFFFFF1A),
    hover: (0x0000000A, 0xFFFFFF0F),
    green: (0x28CD41FF, 0x32D74BFF),
    yellow: (0xFFCC00FF, 0xFFD60AFF),
    orange: (0xFF9500FF, 0xFF9F0AFF),
    red: (0xFF3B30FF, 0xFF453AFF),
};
#[cfg(target_os = "macos")]
const SCALE: Scale = [13., 11., 15., 17., 26.];

#[cfg(target_os = "windows")]
const PALETTE: Palette = Palette {
    // Fluent's base layer, its content layer and card fill.
    sidebar: (0xF3F3F3FF, 0x202020FF),
    content: (0xF9F9F9FF, 0x272727FF),
    group: (0xFFFFFFFF, 0x2D2D2DFF),
    fill: (0x0000000A, 0xFFFFFF0F),
    bar: (0xF3F3F3FF, 0x202020FF),
    text: (0x1A1A1AFF, 0xFFFFFFFF),
    secondary: (0x5F5F5FFF, 0xC5C5C5FF),
    tertiary: (0x8A8A8AFF, 0x9A9A9AFF),
    separator: (0xE5E5E5FF, 0x3B3B3BFF),
    selection: (0x00000009, 0xFFFFFF0F),
    hover: (0x00000006, 0xFFFFFF0B),
    green: (0x0F7B0FFF, 0x6CCB5FFF),
    yellow: (0x9D5D00FF, 0xFCE100FF),
    orange: (0xF7630CFF, 0xF7630CFF),
    red: (0xC42B1CFF, 0xFF99A4FF),
};
#[cfg(target_os = "windows")]
const SCALE: Scale = [14., 12., 20., 16., 28.];

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const PALETTE: Palette = Palette {
    // libadwaita's sidebar, window, card and dim-label colours.
    sidebar: (0xEBEBEDFF, 0x2E2E32FF),
    content: (0xFAFAFBFF, 0x222226FF),
    group: (0xFFFFFFFF, 0x343438FF),
    fill: (0x0000060F, 0xFFFFFF14),
    bar: (0xEBEBEDFF, 0x2E2E32FF),
    text: (0x000006CC, 0xFFFFFFFF),
    secondary: (0x0000068C, 0xFFFFFF8C),
    tertiary: (0x00000659, 0xFFFFFF59),
    separator: (0x0000061F, 0xFFFFFF1A),
    selection: (0x0000061A, 0xFFFFFF1A),
    hover: (0x0000060D, 0xFFFFFF0D),
    green: (0x26A269FF, 0x8FF0A4FF),
    yellow: (0x9C6E03FF, 0xF8E45CFF),
    orange: (0xC64600FF, 0xFFA348FF),
    red: (0xE01B24FF, 0xFF7B63FF),
};
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const SCALE: Scale = [14.5, 12., 17., 17., 26.];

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
        let [body, small, section, subtitle, large] = SCALE.map(px);
        Self {
            sidebar: pick(p.sidebar),
            content: pick(p.content),
            group: pick(p.group),
            fill: pick(p.fill),
            bar: pick(p.bar),
            text: pick(p.text),
            secondary: pick(p.secondary),
            tertiary: pick(p.tertiary),
            separator: pick(p.separator),
            selection: pick(p.selection),
            hover: pick(p.hover),
            green: pick(p.green),
            yellow: pick(p.yellow),
            orange: pick(p.orange),
            red: pick(p.red),
            accent: rgb(0xD81B60).into(),
            body,
            small,
            section,
            subtitle,
            large,
            control_radius: px(if cfg!(target_os = "windows") {
                4.
            } else {
                999.
            }),
            group_radius: px(if cfg!(target_os = "windows") { 8. } else { 10. }),
            titlebar_inset: px(if cfg!(target_os = "macos") { 40. } else { 8. }),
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
        traffic_light_position: cfg!(target_os = "macos").then(|| point(px(16.), px(16.))),
    }
}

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
