//! Effect layers: colour adjustments and filters, and the styles of a layer.
//!
//! What exists, with every range and default, is in `static/effects.json`,
//! which the browser and the app read too. Each effect turns the picture
//! below its layer into a new one; opacity, blend mode and mask then work as
//! for any other layer. Lengths follow the size of the picture, so a preview
//! and the full-size export look alike.
use crate::{
    effects::{FULL, Work, limit},
    layers::{Sources, hex},
};
use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use serde_json::Value;
use std::{collections::HashMap, sync::LazyLock};

mod art;
mod blur;
mod distort;
mod render;
mod sketch;
mod style;
mod stylize;
mod tone;
pub(crate) mod tools;
pub(crate) use distort::skin_of;
pub(crate) use style::{Shape, over, pattern, under};
use tools::{Pic, Px};

/// `static/effects.json` as it is, for the screens.
pub const CATALOG: &str = include_str!("../../../../static/effects.json");

enum Kind {
    Number { min: f64, max: f64, def: f64 },
    Choice { ids: Vec<String>, def: String },
    Color(Px),
    Flag(bool),
    Photo,
}
/// The parameters of one effect or style, by key. Keys on a page start with
/// the page's id and an underscore.
type Params = HashMap<String, Kind>;

struct Spec {
    blends: Vec<String>,
    effects: HashMap<String, Params>,
    styles: HashMap<String, Params>,
}

fn param(v: &Value, page: &str, nth: usize) -> Option<(String, Kind)> {
    let name = |key: &str| {
        if page.is_empty() {
            key.to_owned()
        } else {
            format!("{page}_{key}")
        }
    };
    if let Some(a) = v.as_array() {
        let def = a.get(5)?;
        let def = def.as_f64().or_else(|| def.get(nth)?.as_f64())?;
        let kind = Kind::Number {
            min: a.get(2)?.as_f64()?,
            max: a.get(3)?.as_f64()?,
            def,
        };
        return Some((name(a.first()?.as_str()?), kind));
    }
    let key = name(v["key"].as_str()?);
    let kind = if let Some(c) = v["color"].as_str() {
        Kind::Color(hex(c)?)
    } else if let Some(f) = v["flag"].as_bool() {
        Kind::Flag(f)
    } else if v["photo"] == true {
        Kind::Photo
    } else {
        let ids = v["choices"]
            .as_array()?
            .iter()
            .map(|c| c[0].as_str().map(str::to_owned))
            .collect::<Option<_>>()?;
        Kind::Choice {
            ids,
            def: v["def"].as_str()?.to_owned(),
        }
    };
    Some((key, kind))
}
fn params(e: &Value) -> Params {
    let list = |k: &str| e[k].as_array().cloned().unwrap_or_default();
    let mut out = Params::new();
    let pages = list("pages");
    for p in list("params") {
        if pages.is_empty() {
            out.extend(param(&p, "", 0));
        }
        for (i, page) in pages.iter().enumerate() {
            out.extend(param(&p, page[0].as_str().unwrap_or_default(), i));
        }
    }
    for p in list("common") {
        out.extend(param(&p, "", 0));
    }
    out
}
static SPEC: LazyLock<Spec> = LazyLock::new(|| {
    let v: Value = serde_json::from_str(CATALOG).unwrap_or_default();
    let all = |k: &str| {
        v[k].as_array()
            .into_iter()
            .flatten()
            .map(|e| (e["id"].as_str().unwrap_or_default().to_owned(), params(e)))
            .collect()
    };
    Spec {
        blends: v["blends"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|b| b[0].as_str().map(str::to_owned))
            .collect(),
        effects: all("effects"),
        styles: all("styles"),
    }
});

/// The blend modes a layer can have.
pub fn blends() -> &'static [String] {
    &SPEC.blends
}

fn valid(params: &Params, v: &Value, skip: &str) -> bool {
    v.as_object().is_some_and(|o| {
        o.iter()
            .filter(|(k, _)| *k != skip)
            .all(|(k, x)| match params.get(k) {
                Some(Kind::Number { min, max, .. }) => {
                    x.as_f64().is_some_and(|n| (*min..=*max).contains(&n))
                }
                Some(Kind::Choice { ids, .. }) => {
                    x.as_str().is_some_and(|s| ids.iter().any(|i| i == s))
                }
                Some(Kind::Color(_)) => x.as_str().and_then(hex).is_some(),
                Some(Kind::Flag(_)) => x.is_boolean(),
                Some(Kind::Photo) => x.as_str().is_some_and(|s| s.len() <= 200),
                // The name of the photo, kept for the screens.
                None => k == "assetName" && x.as_str().is_some_and(|s| s.chars().count() <= 200),
            })
    })
}
pub(crate) fn valid_effect(v: &Value) -> bool {
    v["type"]
        .as_str()
        .and_then(|t| SPEC.effects.get(t))
        .is_some_and(|p| valid(p, v, "type"))
}
/// `style`: one object per style in use, which `off` can switch off.
pub(crate) fn valid_style(v: &Value) -> bool {
    v.as_object().is_some_and(|o| {
        o.iter().all(|(id, s)| {
            SPEC.styles.get(id).is_some_and(|p| valid(p, s, "off"))
                && (s["off"].is_null() || s["off"].is_boolean())
        })
    })
}

/// The settings of an effect, with the catalogue's ranges and defaults.
pub(crate) struct P<'a> {
    params: &'a Params,
    v: &'a Value,
}
impl P<'_> {
    pub fn n(&self, key: &str) -> f32 {
        match self.params.get(key) {
            Some(Kind::Number { min, max, def }) => self.v[key]
                .as_f64()
                .filter(|n| n.is_finite())
                .unwrap_or(*def)
                .clamp(*min, *max) as f32,
            _ => 0.,
        }
    }
    /// A value in percent as 0..1.
    pub fn pc(&self, key: &str) -> f32 {
        self.n(key) * 0.01
    }
    /// A value on a page of the effect.
    pub fn on(&self, page: &str, key: &str) -> f32 {
        if page.is_empty() {
            self.n(key)
        } else {
            self.n(&format!("{page}_{key}"))
        }
    }
    pub fn color(&self, key: &str) -> Px {
        match self.params.get(key) {
            Some(Kind::Color(def)) => self.v[key]
                .as_str()
                .and_then(hex)
                .unwrap_or(*def)
                .map(|v| v / FULL),
            _ => [0.; 3],
        }
    }
    pub fn flag(&self, key: &str) -> bool {
        match self.params.get(key) {
            Some(Kind::Flag(def)) => self.v[key].as_bool().unwrap_or(*def),
            _ => false,
        }
    }
    pub fn choice(&self, key: &str) -> &str {
        match self.params.get(key) {
            Some(Kind::Choice { ids, def }) => self.v[key]
                .as_str()
                .filter(|s| ids.iter().any(|i| i == s))
                .unwrap_or(def),
            _ => "",
        }
    }
    pub fn seed(&self) -> u32 {
        self.n("seed") as u32 * 7919 + 11
    }
}

/// What an effect works on.
pub(crate) struct Cx<'a> {
    pub p: P<'a>,
    /// Pixels per unit of length: 1/2000 of the long edge.
    pub u: f32,
    pub other: Option<Pic>,
}
impl Cx<'_> {
    /// A length in pixels.
    pub fn len(&self, key: &str) -> f32 {
        self.p.n(key) * self.u
    }
    /// The point an effect is centred on, in pixels.
    pub fn centre(&self, pic: &Pic) -> (f32, f32) {
        (self.p.n("x") * pic.w as f32, self.p.n("y") * pic.h as f32)
    }
}

pub(crate) fn picture(img: &Work) -> Pic {
    let px = img
        .as_raw()
        .par_chunks_exact(3)
        .map(|p| [p[0] / FULL, p[1] / FULL, p[2] / FULL])
        .collect();
    Pic {
        w: img.width() as usize,
        h: img.height() as usize,
        px,
    }
}
pub(crate) fn work(p: Pic) -> Result<Work> {
    let data =
        p.px.par_iter()
            .flat_map_iter(|c| c.map(|v| limit(v * FULL)))
            .collect();
    Work::from_raw(p.w as u32, p.h as u32, data).context("画像サイズが無効です。")
}
pub(crate) fn frame(src: &crate::Rgb16Image) -> Pic {
    let px = src
        .as_raw()
        .par_chunks_exact(3)
        .map(|p| [0, 1, 2].map(|k| f32::from(p[k]) / FULL))
        .collect();
    Pic {
        w: src.width() as usize,
        h: src.height() as usize,
        px,
    }
}

/// Apply the effect that `v` describes to a copy of the picture. `None` when
/// the effect needs another photo that is not there.
pub(crate) fn run(img: &Work, v: &Value, sources: &Sources) -> Result<Option<Work>> {
    let id = v["type"].as_str().unwrap_or_default();
    let params = SPEC.effects.get(id).context("未対応の効果です。")?;
    let other = v["asset"]
        .as_str()
        .and_then(|a| sources.get(a))
        .filter(|s| s.width() > 0 && s.height() > 0);
    if params.values().any(|k| matches!(k, Kind::Photo)) && other.is_none() {
        return Ok(None);
    }
    let pic = picture(img);
    if pic.w < 2 || pic.h < 2 {
        return Ok(None);
    }
    let cx = Cx {
        p: P { params, v },
        u: pic.long() / 2000.,
        other: other.map(frame),
    };
    for family in [
        tone::run,
        blur::run,
        distort::run,
        render::run,
        stylize::run,
        art::run,
        sketch::run,
    ] {
        if let Some(out) = family(id, &pic, &cx) {
            return work(out).map(Some);
        }
    }
    bail!("未対応の効果です。")
}

/// A small picture that shows what effect `id` does with its first settings.
/// An effect whose settings start neutral gets some that show it.
pub fn sample(img: &image::RgbImage, id: &str) -> Option<image::RgbImage> {
    let mut v = serde_json::json!({ "type": id });
    let shown: &[(&str, f64)] = match id {
        "levels" => &[("gamma", 1.6), ("black", 20.)],
        "exposure" => &[("exposure", 0.8)],
        "balance" => &[("m_cr", 60.), ("m_yb", -40.)],
        "hsl" => &[("hue", 40.), ("sat", 20.)],
        "mixer" => &[("r_r", 60.), ("r_g", 60.), ("b_b", 70.)],
        "selective" => &[("neutral_c", 30.), ("neutral_y", -20.)],
        "zones" => &[("dark_exposure", 1.5), ("high_exposure", -1.)],
        "log-wheels" => &[("s_b", 40.), ("h_r", 40.)],
        "versus" => &[("ss_v1", 100.), ("ss_v2", 100.)],
        "lens-fix" => &[("distort", 60.)],
        _ => &[],
    };
    for (k, n) in shown {
        v[k] = Value::from(*n);
    }
    let raw = img.as_raw().iter().map(|v| *v as f32 * 257.).collect();
    let work = Work::from_raw(img.width(), img.height(), raw)?;
    // The effect that compares two photos compares this one with itself, turned.
    let other = image::imageops::rotate180(img);
    let other = crate::Rgb16Image::from_raw(
        other.width(),
        other.height(),
        other.as_raw().iter().map(|v| *v as u16 * 257).collect(),
    )?;
    v["asset"] = Value::from("sample");
    if !valid_effect(&v) {
        v.as_object_mut()?.remove("asset");
    }
    let out = run(&work, &v, &Sources::from([("sample".to_owned(), other)])).ok()??;
    image::RgbImage::from_raw(
        out.width(),
        out.height(),
        out.as_raw()
            .iter()
            .map(|v| (v / 257.).round().clamp(0., 255.) as u8)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample(w: u32, h: u32) -> Work {
        let mut img = Work::new(w, h);
        for (x, y, p) in img.enumerate_pixels_mut() {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let ring = ((u - 0.5).hypot(v - 0.5) * 30.).sin() * 0.2;
            // A square with hard edges, and fine lines.
            let block = if (0.6..0.85).contains(&u) && (0.55..0.9).contains(&v) {
                0.45
            } else {
                0.
            };
            let line = if v > 0.92 && x % 3 == 0 { 0.4 } else { 0. };
            p.0 = [u + ring - block, v - block - line, 1. - u * v - line]
                .map(|c| c.clamp(0., 1.) * FULL);
        }
        img
    }
    fn sources() -> Sources {
        let mut other = crate::Rgb16Image::new(20, 30);
        for (x, y, p) in other.enumerate_pixels_mut() {
            p.0 = [x as u16 * 3000, y as u16 * 2000, 20000];
        }
        Sources::from([("other".to_owned(), other)])
    }

    #[test]
    fn the_catalogue_is_complete() {
        let v: Value = serde_json::from_str(CATALOG).unwrap();
        assert_eq!(blends().len(), 27);
        let groups: Vec<&str> = v["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g[0].as_str().unwrap())
            .collect();
        let list = v["effects"].as_array().unwrap();
        assert_eq!(SPEC.effects.len(), list.len(), "an effect is listed twice");
        for e in list.iter().chain(v["styles"].as_array().unwrap()) {
            let count = |k: &str| e[k].as_array().map_or(0, Vec::len);
            let expected = count("params") * count("pages").max(1) + count("common");
            assert_eq!(params(e).len(), expected, "{}", e["id"]);
            for (key, kind) in params(e) {
                match kind {
                    Kind::Number { min, max, def } => {
                        assert!(min < max && (min..=max).contains(&def), "{} {key}", e["id"])
                    }
                    Kind::Choice { ids, def } => assert!(ids.contains(&def), "{} {key}", e["id"]),
                    _ => {}
                }
            }
            if !e["group"].is_null() {
                assert!(
                    groups.contains(&e["group"].as_str().unwrap()),
                    "{}",
                    e["id"]
                );
            }
        }
    }

    /// Every effect does something, unless its defaults are neutral.
    #[test]
    fn every_effect_draws() {
        let img = sample(320, 200);
        let sources = sources();
        let neutral = [
            "levels",
            "exposure",
            "balance",
            "hsl",
            "mixer",
            "selective",
            "zones",
            "log-wheels",
            "versus",
            "lens-fix",
        ];
        SPEC.effects.par_iter().for_each(|(id, _)| {
            let out = run(&img, &json!({"type": id, "asset": "other"}), &sources)
                .unwrap()
                .unwrap();
            assert_eq!(out.dimensions(), img.dimensions());
            let change = out
                .as_raw()
                .iter()
                .zip(img.as_raw())
                .map(|(a, b)| (a - b).abs())
                .fold(0., f32::max);
            assert_eq!(
                change > 0.004 * FULL,
                !neutral.contains(&id.as_str()),
                "{id} changes {change}"
            );
        });
    }

    #[test]
    fn every_effect_has_a_sample() {
        let img =
            image::RgbImage::from_fn(48, 32, |x, y| image::Rgb([x as u8 * 5, y as u8 * 7, 90]));
        for (id, _) in &SPEC.effects {
            let out = super::sample(&img, id).unwrap_or_else(|| panic!("{id}"));
            assert_eq!(out.dimensions(), img.dimensions(), "{id}");
        }
        assert!(super::sample(&img, "nothing").is_none());
        for id in [
            "levels",
            "exposure",
            "balance",
            "hsl",
            "mixer",
            "selective",
            "zones",
            "log-wheels",
            "versus",
            "lens-fix",
        ] {
            assert_ne!(super::sample(&img, id).unwrap(), img, "{id}");
        }
    }

    /// At both ends of every range the pixels stay real numbers in range.
    #[test]
    fn every_setting_is_safe() {
        let img = sample(60, 40);
        let sources = sources();
        SPEC.effects.par_iter().for_each(|(id, params)| {
            let base = json!({"type": id, "asset": "other"});
            for (key, kind) in params {
                let tries: Vec<Value> = match kind {
                    Kind::Number { min, max, .. } => vec![json!(min), json!(max)],
                    Kind::Choice { ids, .. } => ids.iter().map(|i| json!(i)).collect(),
                    Kind::Flag(f) => vec![json!(!f)],
                    _ => vec![],
                };
                for x in tries {
                    let mut v = base.clone();
                    v[key.as_str()] = x;
                    let mut check = v.clone();
                    if !params.values().any(|k| matches!(k, Kind::Photo)) {
                        check.as_object_mut().unwrap().remove("asset");
                    }
                    assert!(valid_effect(&check), "{v}");
                    let out = run(&img, &v, &sources).unwrap().unwrap();
                    assert!(out.as_raw().iter().all(|n| (0. ..=FULL).contains(n)), "{v}");
                }
            }
        });
    }

    #[test]
    fn unknown_settings_are_refused() {
        assert!(valid_effect(&json!({"type":"levels","r_black":20})));
        assert!(!valid_effect(&json!({"type":"levels","black":-4})));
        assert!(!valid_effect(&json!({"type":"levels","extra":1})));
        assert!(!valid_effect(&json!({"type":"nothing"})));
        assert!(valid_style(&json!({"shadow":{"size":20,"off":true}})));
        assert!(!valid_style(&json!({"shadow":{"size":-20}})));
        assert!(!valid_style(&json!({"shade":{}})));
    }

    /// The same settings on a picture of twice the size look the same.
    #[test]
    fn size_does_not_change_the_look() {
        let (small, large) = (sample(300, 200), sample(600, 400));
        for id in [
            "gaussian",
            "twirl",
            "vignette",
            "clouds",
            "levels",
            "hdr-toning",
            "iris",
        ] {
            let v = json!({"type": id, "radius": 40, "gamma": 1.4});
            let a = run(&small, &v, &Sources::new()).unwrap().unwrap();
            let b = run(&large, &v, &Sources::new()).unwrap().unwrap();
            let (mut sum, mut n) = (0f32, 0f32);
            for y in 2..38 {
                for x in 2..58 {
                    let p = a.get_pixel(x * 5, y * 5).0;
                    let q = b.get_pixel(x * 10, y * 10).0;
                    for c in 0..3 {
                        sum += (p[c] - q[c]).abs() / FULL;
                        n += 1.;
                    }
                }
            }
            assert!(sum / n < 0.03, "{id} {}", sum / n);
        }
    }
}
