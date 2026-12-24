//! UI colours. The themes come from `static/themes.json`, which the browser
//! uses too; colours the person changed are kept in the preferences.
#![allow(non_snake_case)]
use serde_json::Value as V;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// The order of `fields` in themes.json.
pub(super) const FIELDS: [&str; 8] = [
    "panel", "strip", "edge", "line", "ink", "dim", "accent", "primary",
];
static COLORS: [AtomicU32; 8] = [
    AtomicU32::new(0x282828),
    AtomicU32::new(0x222222),
    AtomicU32::new(0x121212),
    AtomicU32::new(0x414141),
    AtomicU32::new(0xeeeeee),
    AtomicU32::new(0xadadad),
    AtomicU32::new(0x75bdff),
    AtomicU32::new(0x1678df),
];

fn get(i: usize) -> u32 {
    COLORS[i].load(Relaxed)
}

/// UI styles: the shape and material of the panels, as the browser's
/// `static/ui-styles.css`. Colours stay the theme's.
pub(crate) const UI_STYLES: [(&str, &str); 4] = [
    ("standard", "標準"),
    ("glass", "Glass（ガラス）"),
    ("dial", "Dial（ダイヤル）"),
    ("spatial", "Spatial（空間）"),
];
pub(crate) const GLASS: usize = 1;
pub(crate) const DIAL: usize = 2;
pub(crate) const SPATIAL: usize = 3;
static STYLE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub(crate) fn STYLE_NOW() -> usize {
    STYLE.load(Relaxed)
}

pub(super) fn set_style(i: usize) {
    STYLE.store(i.min(UI_STYLES.len() - 1), Relaxed);
}

pub(crate) fn PANEL() -> u32 {
    match STYLE_NOW() {
        DIAL => mix(get(0), 0, 0.75),
        SPATIAL => mix(get(0), 0xffffff, 0.035),
        _ => get(0),
    }
}
pub(crate) fn BG() -> u32 {
    match STYLE_NOW() {
        DIAL => 0x000000,
        SPATIAL => mix(get(1), 0x0d0e11, 0.45),
        GLASS => mix(get(1), 0x0b0c10, 0.5),
        _ => get(1),
    }
}
pub(crate) fn LINE() -> u32 {
    match STYLE_NOW() {
        DIAL => mix(get(3), 0, 0.55),
        // Glass: a faint light line, like white at 12% over the panel.
        GLASS => mix(get(0), 0xffffff, 0.12),
        _ => get(3),
    }
}

/// The fill of a panel's content. In the floating styles the card around
/// it paints the fill instead (see `card`): GPUI clips children to a
/// rectangle, so a filled child would show square corners inside the
/// card's rounded ones.
pub(crate) fn SURFACE() -> gpui::Rgba {
    if floating() {
        return gpui::rgba(0);
    }
    gpui::rgba((PANEL() << 8) | 0xff)
}

/// The line between panels; none inside a floating card, which has its own
/// rounded border.
pub(crate) fn PANEL_EDGE() -> gpui::Rgba {
    if floating() {
        return gpui::rgba(0);
    }
    gpui::rgba((LINE() << 8) | 0xff)
}

/// The fill of a floating card.
pub(crate) fn CARD_FILL() -> gpui::Rgba {
    if STYLE_NOW() == GLASS {
        // Smoked glass over the blurred photo: the panel colour, darkened.
        return gpui::rgba((mix(get(0), 0x101014, 0.55) << 8) | 0x9e);
    }
    gpui::rgba((PANEL() << 8) | 0xff)
}

/// A Glass dialog: nearly opaque, so text stays readable over the dimmed app.
pub(crate) fn glass_sheet() -> gpui::Rgba {
    gpui::rgba((mix(get(0), 0x101014, 0.4) << 8) | 0xf2)
}

/// The text on a Glass control that is switched on (a white pill).
pub(crate) const GLASS_INK: u32 = 0x121214;

/// A button or chip in the current style: (fill, hover fill, text).
pub(crate) fn control_colors(on: bool) -> (gpui::Rgba, gpui::Rgba, u32) {
    use gpui::{rgb, rgba};
    if STYLE_NOW() == GLASS {
        return if on {
            (rgba(0xf5f5f7eb), rgba(0xffffffff), GLASS_INK)
        } else {
            (rgba(0xffffff17), rgba(0xffffff2b), 0xf5f5f7)
        };
    }
    if on {
        (rgb(ACCENT()), rgb(ACCENT()), TEXT())
    } else if STYLE_NOW() == SPATIAL {
        // One step above the cards, which have the plain button colour.
        let lift = |t| rgb(mix(get(0), get(4), t));
        (lift(0.13), lift(0.19), TEXT())
    } else {
        (rgb(BTN()), rgb(BTN_HOVER()), TEXT())
    }
}

/// Whether panels float apart as cards.
pub(crate) fn floating() -> bool {
    matches!(STYLE_NOW(), GLASS | SPATIAL)
}

/// Rounds, outlines and lifts a panel in the Glass and Spatial styles.
pub(crate) fn card<E: gpui::Styled>(e: E) -> E {
    use gpui::{px, rgba};
    match STYLE_NOW() {
        GLASS => e
            .bg(CARD_FILL())
            .rounded(px(22.))
            .border_1()
            .border_color(rgba(0xffffff26))
            .shadow(vec![
                gpui::BoxShadow {
                    color: gpui::hsla(0., 0., 0., 0.38),
                    offset: gpui::point(px(0.), px(18.)),
                    blur_radius: px(48.),
                    spread_radius: px(-6.),
                    inset: false,
                },
                gpui::BoxShadow {
                    color: gpui::hsla(0., 0., 1., 0.10),
                    offset: gpui::point(px(0.), px(1.)),
                    blur_radius: px(0.),
                    spread_radius: px(0.),
                    inset: true,
                },
            ])
            .overflow_hidden(),
        SPATIAL => e
            .bg(CARD_FILL())
            .rounded(px(14.))
            .border_1()
            .border_color(rgba(0xffffff17))
            .shadow_lg()
            .overflow_hidden(),
        _ => e,
    }
}
pub(crate) fn TEXT() -> u32 {
    get(4)
}
pub(crate) fn DIM() -> u32 {
    get(5)
}
/// Selected buttons and chips: the theme's button colour, under light text.
pub(crate) fn ACCENT() -> u32 {
    get(7)
}
/// Highlights drawn as text or lines.
pub(crate) fn HIGHLIGHT() -> u32 {
    get(6)
}
/// Unselected buttons: the panel lifted towards the text colour.
pub(crate) fn BTN() -> u32 {
    mix(get(0), get(4), 0.07)
}
pub(crate) fn BTN_HOVER() -> u32 {
    mix(get(0), get(4), 0.13)
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |c: u32, s: u32| ((c >> s) & 0xff) as f32;
    let one = |s| ((ch(a, s) * (1. - t) + ch(b, s) * t).round() as u32) << s;
    one(16) | one(8) | one(0)
}

pub(super) fn parse_hex(s: &str) -> Option<u32> {
    let h = s.strip_prefix('#')?;
    (h.len() == 6).then(|| u32::from_str_radix(h, 16).ok())?
}

pub(super) fn hex(c: u32) -> String {
    format!("#{c:06x}")
}

pub(super) fn data() -> &'static V {
    static DATA: std::sync::OnceLock<V> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("../../static/themes.json")).unwrap_or_default()
    })
}

pub(super) fn themes() -> Vec<V> {
    data()["themes"].as_array().cloned().unwrap_or_default()
}

/// The theme's own colours, in `FIELDS` order.
pub(super) fn base(theme: usize) -> [u32; 8] {
    let list = themes();
    let t = list.get(theme).or(list.first());
    let mut out = [0; 8];
    for (i, f) in FIELDS.iter().enumerate() {
        out[i] = t
            .and_then(|t| t["colors"][*f].as_str())
            .and_then(parse_hex)
            .unwrap_or_else(|| get(i));
    }
    out
}

/// A colour set of `palettes.json` (my colours), in `FIELDS` order.
pub(super) fn palette_colors(v: &V) -> Option<[u32; 8]> {
    let mut out = [0; 8];
    for (i, f) in FIELDS.iter().enumerate() {
        out[i] = parse_hex(&v[*f].as_str()?.to_lowercase())?;
    }
    Some(out)
}

pub(super) fn apply(theme: usize, custom: &[Option<u32>; 8]) {
    let b = base(theme);
    for i in 0..8 {
        COLORS[i].store(custom[i].unwrap_or(b[i]), Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_parse() {
        assert!(themes().len() >= 5);
        let fields: Vec<&str> = data()["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f[0].as_str().unwrap())
            .collect();
        assert_eq!(fields, FIELDS);
        for t in themes() {
            for f in FIELDS {
                assert!(parse_hex(t["colors"][f].as_str().unwrap()).is_some(), "{f}");
            }
        }
        assert_eq!(mix(0x000000, 0xffffff, 0.5), 0x808080);
        assert_eq!(parse_hex("#1a2B3c"), Some(0x1a2b3c));
        assert_eq!(parse_hex("1a2b3c"), None);
    }
}
