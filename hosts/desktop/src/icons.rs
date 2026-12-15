//! The app's icons, drawn for it after the SF Symbols the Mac app shows: gpui paints an SVG's shape in the element's
//! text colour.

use std::borrow::Cow;

use anyhow::Result;
use gpui::{AssetSource, Hsla, SharedString, Svg, prelude::*, px, svg};

const STROKE: &str = r#"fill="none" stroke="black" stroke-linecap="round" stroke-linejoin="round""#;

fn icon_svg(name: &str) -> Option<String> {
    let body = match name {
        "play" => r#"<path d="M7 4.6v14.8a1.1 1.1 0 0 0 1.7.95l11.6-7.4a1.1 1.1 0 0 0 0-1.9L8.7 3.65A1.1 1.1 0 0 0 7 4.6z"/>"#.to_string(),
        "pause" => r#"<rect x="5.5" y="4" width="4.5" height="16" rx="1.4"/><rect x="14" y="4" width="4.5" height="16" rx="1.4"/>"#.to_string(),
        "backward" => r#"<path d="M11.5 6.2v11.6a.9.9 0 0 1-1.4.75L2.6 13.2a1.4 1.4 0 0 1 0-2.4l7.5-5.35a.9.9 0 0 1 1.4.75zM21.5 6.2v11.6a.9.9 0 0 1-1.4.75l-7.5-5.35a1.4 1.4 0 0 1 0-2.4l7.5-5.35a.9.9 0 0 1 1.4.75z"/>"#.to_string(),
        "forward" => r#"<path d="M12.5 6.2v11.6a.9.9 0 0 0 1.4.75l7.5-5.35a1.4 1.4 0 0 0 0-2.4l-7.5-5.35a.9.9 0 0 0-1.4.75zM2.5 6.2v11.6a.9.9 0 0 0 1.4.75l7.5-5.35a1.4 1.4 0 0 0 0-2.4L3.9 5.45a.9.9 0 0 0-1.4.75z"/>"#.to_string(),
        "shuffle" => format!(
            r#"<g {STROKE} stroke-width="2"><path d="M3 7h3.5c2 0 3.3 1 4.4 2.6l2.2 3.3C14.2 14.5 15.5 17 18 17h3"/><path d="M3 17h3.5c1.4 0 2.4-.5 3.2-1.3M14.3 8.3C15.1 7.5 16.1 7 17.5 7H21"/><path d="M18.5 4.5 21 7l-2.5 2.5M18.5 14.5 21 17l-2.5 2.5"/></g>"#
        ),
        "repeat" => format!(
            r#"<g {STROKE} stroke-width="2"><path d="M4 11V9.5A3.5 3.5 0 0 1 7.5 6H20"/><path d="M17 3l3 3-3 3"/><path d="M20 13v1.5a3.5 3.5 0 0 1-3.5 3.5H4"/><path d="M7 21l-3-3 3-3"/></g>"#
        ),
        "repeat-one" => format!(
            r#"<g {STROKE} stroke-width="2"><path d="M4 11V9.5A3.5 3.5 0 0 1 7.5 6H20"/><path d="M17 3l3 3-3 3"/><path d="M20 13v1.5a3.5 3.5 0 0 1-3.5 3.5H4"/><path d="M7 21l-3-3 3-3"/></g><path d="M11 10.2l1.6-1h1v6.3h-1.4v-4.6l-1.2.7z"/>"#
        ),
        "list" => format!(
            r#"<g {STROKE} stroke-width="2"><path d="M9 6h11M9 12h11M9 18h11"/></g><circle cx="4.5" cy="6" r="1.4"/><circle cx="4.5" cy="12" r="1.4"/><circle cx="4.5" cy="18" r="1.4"/>"#
        ),
        "disc" => format!(
            r#"<g {STROKE} stroke-width="2"><circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="2.6"/><path d="M7.4 9.2a5.5 5.5 0 0 1 1.8-1.8" opacity=".7"/></g>"#
        ),
        "note" => r#"<path d="M18.5 3.3v11.9a3.3 3.3 0 1 1-1.8-2.95V7.6l-7.4 1.9v7.7a3.3 3.3 0 1 1-1.8-2.95V6.4a1 1 0 0 1 .75-.97l9-2.3a1 1 0 0 1 1.25.97z"/>"#.to_string(),
        "record" => format!(r#"<g {STROKE} stroke-width="2"><circle cx="12" cy="12" r="9"/></g><circle cx="12" cy="12" r="4.6"/>"#),
        "stop" => r#"<rect x="5" y="5" width="14" height="14" rx="2.5"/>"#.to_string(),
        "chevron-left" => format!(r#"<g {STROKE} stroke-width="2.4"><path d="M15 4.5 7.5 12l7.5 7.5"/></g>"#),
        "chevrons" => format!(r#"<g {STROKE} stroke-width="2.2"><path d="M8 9.5l4-4 4 4M8 14.5l4 4 4-4"/></g>"#),
        "plus" => format!(r#"<g {STROKE} stroke-width="2.4"><path d="M12 4.5v15M4.5 12h15"/></g>"#),
        "check" => format!(r#"<g {STROKE} stroke-width="2.6"><path d="M4.5 12.5l4.8 4.8L19.5 7"/></g>"#),
        "check-circle" => r#"<path fill-rule="evenodd" d="M12 2.5a9.5 9.5 0 1 1 0 19 9.5 9.5 0 0 1 0-19zm4.4 6.3a1 1 0 0 0-1.4.1l-4.1 4.9-2-2a1 1 0 0 0-1.4 1.4l2.8 2.8a1 1 0 0 0 1.5-.1l4.8-5.7a1 1 0 0 0-.2-1.4z"/>"#.to_string(),
        "info" => format!(r#"<g {STROKE} stroke-width="2"><circle cx="12" cy="12" r="9"/><path d="M12 11v5.5"/></g><circle cx="12" cy="7.8" r="1.3"/>"#),
        "warning" => r#"<path fill-rule="evenodd" d="M10.3 3.6a2 2 0 0 1 3.4 0l8 13.9a2 2 0 0 1-1.7 3H4a2 2 0 0 1-1.7-3zM12 8.5a1.1 1.1 0 0 0-1.1 1.1v4.2a1.1 1.1 0 0 0 2.2 0V9.6A1.1 1.1 0 0 0 12 8.5zm0 7.6a1.3 1.3 0 1 0 0 2.6 1.3 1.3 0 0 0 0-2.6z"/>"#.to_string(),
        "circle-check" => format!(r#"<g {STROKE} stroke-width="2"><circle cx="12" cy="12" r="9"/><path d="M8 12.5l2.8 2.8L16.5 9.5"/></g>"#),
        "hourglass" => format!(r#"<g {STROKE} stroke-width="2"><path d="M7 3h10M7 21h10M8 3c0 5 8 5 8 9s-8 4-8 9M16 3c0 5-8 5-8 9s8 4 8 9"/></g>"#),
        "speaker" => format!(r#"<path d="M4 9.5h3.2L12 5.3v13.4l-4.8-4.2H4a1 1 0 0 1-1-1v-3a1 1 0 0 1 1-1z"/><g {STROKE} stroke-width="2"><path d="M15.5 9.5a3.5 3.5 0 0 1 0 5"/></g>"#),
        "export" => format!(r#"<g {STROKE} stroke-width="2"><path d="M12 3.5v11M7.5 10l4.5 4.5 4.5-4.5"/><path d="M5 15v3.5A1.5 1.5 0 0 0 6.5 20h11a1.5 1.5 0 0 0 1.5-1.5V15"/></g>"#),
        _ => return None,
    };
    Some(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{body}</svg>"#
    ))
}

/// Serves `icons/<name>.svg`.
pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(path
            .strip_prefix("icons/")
            .and_then(|name| name.strip_suffix(".svg"))
            .and_then(icon_svg)
            .map(|svg| Cow::Owned(svg.into_bytes())))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

pub fn icon(name: &str, size: f32, colour: impl Into<Hsla>) -> Svg {
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(px(size))
        .flex_none()
        .text_color(colour.into())
}
