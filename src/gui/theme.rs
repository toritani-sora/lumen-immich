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
pub(crate) fn PANEL() -> u32 {
    get(0)
}
pub(crate) fn BG() -> u32 {
    get(1)
}
pub(crate) fn LINE() -> u32 {
    get(3)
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
