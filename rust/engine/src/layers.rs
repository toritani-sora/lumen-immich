//! Layers composited over the developed photo, bottom first.
//!
//! Each layer has a kind (`adjust`, `fill` or `image`), an opacity, a blend
//! mode and an optional mask. A mask is built from parts, each one of the mask
//! kinds the editor already knows (AI selections, gradients, brush, selection
//! tools), combined in order by adding, subtracting or intersecting.
//!
//! Every mask samples the photo as it was before the first layer, so the order
//! of layers never changes what a mask selects, and a mask that has not
//! changed is reused between renders.
use crate::{
    Rgb16Image,
    effects::{FULL, Glow, Work, curves, limit, mask_map},
    settings::{flag, number},
};
use anyhow::{Result, bail, ensure};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
    sync::{Arc, Mutex},
};

/// `inspect` = [`VIEW`] + i shows layer i's mask as a red overlay.
pub const VIEW: i32 = 2000;
pub const MAX_LAYERS: usize = 30;
pub const MAX_PARTS: usize = 8;
pub const BLENDS: [&str; 13] = [
    "normal",
    "multiply",
    "screen",
    "overlay",
    "soft-light",
    "hard-light",
    "darken",
    "lighten",
    "difference",
    "hue",
    "saturation",
    "color",
    "luminosity",
];
/// Mask kinds a part may use: the same as the editor's masks.
pub const PART_KINDS: [&str; 23] = [
    "subject",
    "background",
    "depth",
    "luma",
    "brush",
    "linear",
    "radial",
    "sky",
    "people",
    "vegetation",
    "water",
    "mountains",
    "buildings",
    "ground",
    "roads",
    "animals",
    "vehicles",
    "rect",
    "lasso",
    "wand",
    "quick",
    "object",
    "all",
];
/// Adjustment sliders of an adjustment layer: key, minimum, maximum.
pub const ADJUST: [(&str, f64, f64); 12] = [
    ("exposure", -5., 5.),
    ("contrast", -100., 100.),
    ("highlights", -100., 100.),
    ("shadows", -100., 100.),
    ("whites", -100., 100.),
    ("blacks", -100., 100.),
    ("temp", -100., 100.),
    ("tint", -100., 100.),
    ("vibrance", -100., 100.),
    ("saturation", -100., 100.),
    ("glow", 0., 100.),
    ("radius", 1., 100.),
];

/// Decoded pixels of other photos, keyed by the asset id an image layer names.
pub type Sources = HashMap<String, Rgb16Image>;

fn layers(settings: &Value) -> &[Value] {
    settings["layers"]
        .as_array()
        .map(|l| &l[..l.len().min(MAX_LAYERS)])
        .unwrap_or_default()
}

/// The photos that image layers reference, so the caller can supply them.
pub fn image_assets(settings: &Value) -> Vec<String> {
    let mut ids: Vec<String> = layers(settings)
        .iter()
        .filter(|l| l["kind"] == "image" && !flag(l, "hidden"))
        .filter_map(|l| l["image"]["asset"].as_str().map(str::to_owned))
        .collect();
    ids.dedup();
    ids
}

/// True when layers change no pixels.
pub fn is_noop(settings: &Value, inspect: i32) -> bool {
    let all = layers(settings);
    !(VIEW..VIEW + all.len() as i32).contains(&inspect)
        && all
            .iter()
            .all(|l| flag(l, "hidden") || number(l, "opacity", 0., 100., 100.) <= 0.)
}

/// Check stored layers: kinds, ranges and sizes. Unknown keys are refused.
pub fn validate_layers(v: &Value) -> Result<()> {
    const BAD: &str = "レイヤーの設定が無効です。";
    let list = v.as_array();
    ensure!(list.is_some_and(|l| l.len() <= MAX_LAYERS), "{BAD}");
    let num = |x: &Value, lo: f64, hi: f64| x.as_f64().is_some_and(|n| (lo..=hi).contains(&n));
    for l in list.into_iter().flatten() {
        let Some(fields) = l.as_object() else { bail!("{BAD}") };
        let kind = l["kind"].as_str().unwrap_or_default();
        ensure!(matches!(kind, "adjust" | "fill" | "image"), "{BAD}");
        for (k, x) in fields {
            let ok = match k.as_str() {
                "kind" => true,
                "id" | "name" => x.as_str().is_some_and(|s| s.chars().count() <= 80),
                "hidden" => x.is_boolean(),
                "opacity" => num(x, 0., 100.),
                "blend" => x.as_str().is_some_and(|b| BLENDS.contains(&b)),
                "mask" => x.is_null() || valid_mask(x),
                "adjust" => kind == "adjust" && valid_adjust(x),
                "fill" => kind == "fill" && valid_fill(x),
                "image" => kind == "image" && valid_image(x),
                _ => false,
            };
            ensure!(ok, "{BAD}");
        }
    }
    Ok(())
}

fn valid_adjust(v: &Value) -> bool {
    v.as_object().is_some_and(|fields| {
        fields.iter().all(|(k, x)| match k.as_str() {
            "curve" | "redCurve" | "greenCurve" | "blueCurve" => x.as_array().is_some_and(|p| {
                p.len() <= crate::tone_curve::MAX_KNOTS
                    && p.iter().all(|q| {
                        q.as_array().is_some_and(|q| {
                            q.len() == 2 && q.iter().all(|n| n.as_f64().is_some_and(|n| (0. ..=1.).contains(&n)))
                        })
                    })
            }),
            "pointColors" => crate::point_color::validate_point_colors(x).is_ok(),
            "glowStyle" => matches!(x.as_str(), Some("glow" | "diffuse" | "halation")),
            _ => ADJUST
                .iter()
                .find(|a| a.0 == k)
                .is_some_and(|&(_, lo, hi)| x.as_f64().is_some_and(|n| (lo..=hi).contains(&n))),
        })
    })
}

fn valid_fill(v: &Value) -> bool {
    v.as_object().is_some_and(|fields| {
        fields.iter().all(|(k, x)| match k.as_str() {
            "color" | "color2" => x.as_str().and_then(hex).is_some(),
            "angle" => x.as_f64().is_some_and(|n| (-180. ..=180.).contains(&n)),
            _ => false,
        })
    })
}

fn valid_image(v: &Value) -> bool {
    v.as_object().is_some_and(|fields| {
        fields.iter().all(|(k, x)| match k.as_str() {
            "asset" => x.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 200),
            "name" => x.as_str().is_some_and(|s| s.chars().count() <= 200),
            "x" | "y" => x.as_f64().is_some_and(|n| (-2. ..=2.).contains(&n)),
            "scale" => x.as_f64().is_some_and(|n| (0.05..=10.).contains(&n)),
            "angle" => x.as_f64().is_some_and(|n| (-180. ..=180.).contains(&n)),
            "flip" => x.is_boolean(),
            _ => false,
        })
    })
}

fn valid_mask(v: &Value) -> bool {
    let Some(fields) = v.as_object() else { return false };
    fields.iter().all(|(k, x)| match k.as_str() {
        "invert" => x.is_boolean(),
        "feather" | "refine" | "density" => x.as_f64().is_some_and(|n| (0. ..=100.).contains(&n)),
        "parts" => x.as_array().is_some_and(|parts| {
            parts.len() <= MAX_PARTS
                && parts.iter().all(|p| {
                    p.as_object().is_some_and(|f| {
                        PART_KINDS.contains(&p["kind"].as_str().unwrap_or_default())
                            && matches!(p["op"].as_str(), None | Some("add" | "subtract" | "intersect"))
                            && f.values().all(|x| x.to_string().len() <= 2_000_000)
                    })
                })
        }),
        _ => false,
    })
}

/// "#rrggbb" as 16-bit channel values.
fn hex(s: &str) -> Option<[f32; 3]> {
    let s = s.strip_prefix('#')?;
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let mut out = [0.; 3];
    for (c, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * c..2 * c + 2], 16).ok()? as f32 * 257.;
    }
    Some(out)
}

/// A cheap fingerprint of the pixels masks sample, so a cached mask is only
/// reused while the photo underneath is the same.
fn fingerprint(img: &Work) -> u64 {
    let raw = img.as_raw();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (img.width(), img.height()).hash(&mut h);
    let step = (raw.len() / 4096).max(1);
    for v in raw.iter().step_by(step) {
        v.to_bits().hash(&mut h);
    }
    h.finish()
}

type MaskCache = Mutex<Vec<(u64, Arc<Vec<f32>>)>>;
static MASKS: MaskCache = Mutex::new(Vec::new());

fn needs_pixels(part: &Value) -> bool {
    !matches!(
        part["kind"].as_str().unwrap_or_default(),
        "brush" | "linear" | "radial" | "rect" | "lasso" | "all"
    )
}

/// The combined mask of one layer, or None when it covers everything.
fn layer_mask(base: &Work, print: u64, mask: &Value) -> Result<Option<Arc<Vec<f32>>>> {
    if !mask.is_object() {
        return Ok(None);
    }
    let parts: Vec<&Value> = mask["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_PARTS)
        .filter(|p| !flag(p, "hidden"))
        .collect();
    let invert = flag(mask, "invert");
    let density = number(mask, "density", 0., 100., 100.) as f32 / 100.;
    if parts.is_empty() && !invert && density >= 1. {
        return Ok(None);
    }
    let key = {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        mask.to_string().hash(&mut h);
        (base.width(), base.height()).hash(&mut h);
        if parts.iter().any(|p| needs_pixels(p)) || number(mask, "refine", 0., 100., 0.) > 0. {
            print.hash(&mut h);
        }
        h.finish()
    };
    if let Some((_, m)) = MASKS.lock().unwrap().iter().find(|(k, _)| *k == key) {
        return Ok(Some(m.clone()));
    }
    let (w, h) = (base.width() as usize, base.height() as usize);
    let first_add = parts
        .first()
        .is_none_or(|p| p["op"] != "subtract" && p["op"] != "intersect");
    let mut alpha: Vec<f32> = vec![if parts.is_empty() || !first_add { 1. } else { 0. }; w * h];
    for p in parts {
        let part = if p["kind"] == "all" {
            vec![1.; w * h]
        } else {
            mask_map(base, p)?
        };
        let op = p["op"].as_str().unwrap_or("add");
        alpha.par_iter_mut().zip(part.par_iter()).for_each(|(a, &b)| {
            let v = *a;
            *a = match op {
                "subtract" => v.min(1. - b),
                "intersect" => v.min(b),
                _ => v.max(b),
            }
        });
    }
    crate::selection::soften(
        w,
        h,
        &mut alpha,
        &json!({"feather": number(mask, "feather", 0., 100., 0.)}),
    );
    crate::selection::refine(
        base,
        &mut alpha,
        &json!({"refine": number(mask, "refine", 0., 100., 0.)}),
    );
    alpha.par_iter_mut().for_each(|a| {
        let v = if invert { 1. - *a } else { *a };
        *a = v.clamp(0., 1.) * density;
    });
    let alpha = Arc::new(alpha);
    let mut cache = MASKS.lock().unwrap();
    cache.retain(|(k, _)| *k != key);
    cache.push((key, alpha.clone()));
    // A few full-size masks at most: drop the oldest beyond a byte budget.
    while cache.len() > 1 && cache.iter().map(|(_, m)| m.len() * 4).sum::<usize>() > 512 << 20 {
        cache.remove(0);
    }
    if cache.len() > 40 {
        cache.remove(0);
    }
    Ok(Some(alpha))
}

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// An adjustment layer's edits on a copy of the composite below it. The
/// exposure, contrast, colour temperature and saturation scales match the
/// editor's masks, so masks moved into layers keep their look.
fn adjust(img: &mut Work, a: &Value) -> Result<()> {
    let glow = Glow::new(img, a);
    let n = |k| number(a, k, -100., 100., 0.) as f32;
    let gain = (number(a, "exposure", -5., 5., 0.) as f32 / 2.2).exp2();
    let contrast = 1. + n("contrast") * 0.0075;
    let (hl, sh) = (n("highlights") * 0.01, n("shadows") * 0.01);
    let wp = 1. - n("whites") * 0.0025;
    let bp = -n("blacks") * 0.0025;
    let temp = n("temp") * 0.003;
    let tint = n("tint") * 0.003;
    let mul = [1. + temp + tint * 0.5, 1. - tint, 1. - temp + tint * 0.5];
    let vib = n("vibrance") * 0.01;
    let sat = 1. + n("saturation") * 0.01;
    let tonal = hl != 0. || sh != 0. || wp != 1. || bp != 0.;
    img.as_mut().par_chunks_exact_mut(3).enumerate().for_each(|(i, p)| {
        let mut x = [p[0], p[1], p[2]];
        if let Some(g) = &glow {
            g.blend(i, &mut x);
        }
        for c in &mut x {
            *c = (*c * gain - 30000.) * contrast + 30000.;
        }
        if tonal {
            let l = ((x[0] * 0.299 + x[1] * 0.587 + x[2] * 0.114) / FULL).clamp(0., 1.);
            let k = (hl * smooth(0.45, 1., l) + sh * (1. - smooth(0., 0.55, l))).exp2();
            for c in &mut x {
                *c = ((*c * k / FULL - bp) / (wp - bp)) * FULL;
            }
        }
        let y = x[0] * 0.299 + x[1] * 0.587 + x[2] * 0.114;
        let mut s = sat;
        if vib != 0. {
            let hi = x[0].max(x[1]).max(x[2]);
            let lo = x[0].min(x[1]).min(x[2]);
            let chroma = if hi > 0. { ((hi - lo) / hi).clamp(0., 1.) } else { 0. };
            s *= 1. + vib * (1. - chroma);
        }
        for c in 0..3 {
            p[c] = limit((y + (x[c] - y) * s) * mul[c]);
        }
    });
    curves(img, a)?;
    crate::point_color::apply(img, a, -1);
    Ok(())
}

fn fill(w: u32, h: u32, f: &Value) -> Work {
    let c1 = f["color"].as_str().and_then(hex).unwrap_or([0.; 3]);
    let c2 = f["color2"].as_str().and_then(hex);
    let (sn, cs) = (number(f, "angle", -180., 180., 90.) as f32).to_radians().sin_cos();
    let (wf, hf) = (w as f32, h as f32);
    let half = (cs * wf).abs().max(1.) * 0.5 + (sn * hf).abs() * 0.5;
    let data = (0..(w * h) as usize)
        .into_par_iter()
        .flat_map_iter(|i| {
            let c = match c2 {
                None => c1,
                Some(c2) => {
                    let x = (i % w as usize) as f32 + 0.5 - wf * 0.5;
                    let y = (i / w as usize) as f32 + 0.5 - hf * 0.5;
                    let t = ((x * cs + y * sn) / (2. * half) + 0.5).clamp(0., 1.);
                    [0, 1, 2].map(|k| c1[k] + (c2[k] - c1[k]) * t)
                }
            };
            c.into_iter()
        })
        .collect();
    Work::from_raw(w, h, data).expect("same dimensions")
}

/// Another photo placed over the canvas: at scale 1 it covers the canvas,
/// centred, offset by x and y in canvas widths and heights. Returns the
/// pixels and how much of each canvas pixel the photo covers.
fn place(w: u32, h: u32, src: &Rgb16Image, g: &Value) -> (Work, Vec<f32>) {
    let (sw, sh) = (src.width() as f32, src.height() as f32);
    let (wf, hf) = (w as f32, h as f32);
    let cover = (wf / sw).max(hf / sh) * number(g, "scale", 0.05, 10., 1.) as f32;
    let cx = (0.5 + number(g, "x", -2., 2., 0.) as f32) * wf;
    let cy = (0.5 + number(g, "y", -2., 2., 0.) as f32) * hf;
    let (sn, cs) = (number(g, "angle", -180., 180., 0.) as f32).to_radians().sin_cos();
    let flip = flag(g, "flip");
    let raw = src.as_raw();
    let at = |x: usize, y: usize, c: usize| f32::from(raw[(y * src.width() as usize + x) * 3 + c]);
    let n = (w * h) as usize;
    let mut data = vec![0.; n * 3];
    let mut cov = vec![0.; n];
    data.par_chunks_exact_mut(3)
        .zip(cov.par_iter_mut())
        .enumerate()
        .for_each(|(i, (p, a))| {
            let dx = (i % w as usize) as f32 + 0.5 - cx;
            let dy = (i / w as usize) as f32 + 0.5 - cy;
            // Undo the rotation, then the scale.
            let mut u = (dx * cs + dy * sn) / cover + sw * 0.5;
            let v = (-dx * sn + dy * cs) / cover + sh * 0.5;
            if flip {
                u = sw - u;
            }
            let edge = (u.min(sw - u).min(v).min(sh - v) * cover + 0.5).clamp(0., 1.);
            if edge <= 0. {
                return;
            }
            *a = edge;
            let (fx, fy) = ((u - 0.5).clamp(0., sw - 1.), (v - 0.5).clamp(0., sh - 1.));
            let (x0, y0) = (fx as usize, fy as usize);
            let (x1, y1) = (
                (x0 + 1).min(src.width() as usize - 1),
                (y0 + 1).min(src.height() as usize - 1),
            );
            let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
            for c in 0..3 {
                let top = at(x0, y0, c) * (1. - tx) + at(x1, y0, c) * tx;
                let bottom = at(x0, y1, c) * (1. - tx) + at(x1, y1, c) * tx;
                p[c] = top * (1. - ty) + bottom * ty;
            }
        });
    (Work::from_raw(w, h, data).expect("same dimensions"), cov)
}

fn lum(c: [f32; 3]) -> f32 {
    c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11
}
fn clip(c: [f32; 3]) -> [f32; 3] {
    let l = lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    c.map(|v| {
        let mut v = v;
        if n < 0. {
            v = l + (v - l) * l / (l - n).max(1e-6);
        }
        if x > 1. {
            v = l + (v - l) * (1. - l) / (x - l).max(1e-6);
        }
        v
    })
}
fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    clip(c.map(|v| v + d))
}
fn sat_of(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}
fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let hi = c[0].max(c[1]).max(c[2]);
    let lo = c[0].min(c[1]).min(c[2]);
    if hi <= lo {
        return [0.; 3];
    }
    c.map(|v| (v - lo) * s / (hi - lo))
}

/// The W3C compositing formulas on 0..1 values: `a` below, `b` the layer.
fn blend_px(mode: &str, a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    let each = |f: &dyn Fn(f32, f32) -> f32| [f(a[0], b[0]), f(a[1], b[1]), f(a[2], b[2])];
    let hard = |a: f32, b: f32| {
        if b <= 0.5 {
            a * 2. * b
        } else {
            let s = 2. * b - 1.;
            a + s - a * s
        }
    };
    match mode {
        "multiply" => each(&|a, b| a * b),
        "screen" => each(&|a, b| a + b - a * b),
        "overlay" => each(&|a, b| hard(b, a)),
        "hard-light" => each(&hard),
        "soft-light" => each(&|a, b| {
            if b <= 0.5 {
                a - (1. - 2. * b) * a * (1. - a)
            } else {
                let d = if a <= 0.25 {
                    ((16. * a - 12.) * a + 4.) * a
                } else {
                    a.sqrt()
                };
                a + (2. * b - 1.) * (d - a)
            }
        }),
        "darken" => each(&|a, b| a.min(b)),
        "lighten" => each(&|a, b| a.max(b)),
        "difference" => each(&|a, b| (a - b).abs()),
        "hue" => set_lum(set_sat(b, sat_of(a)), lum(a)),
        "saturation" => set_lum(set_sat(a, sat_of(b)), lum(a)),
        "color" => set_lum(b, lum(a)),
        "luminosity" => set_lum(a, lum(b)),
        _ => b,
    }
}

fn composite(img: &mut Work, top: &Work, mode: &str, opacity: f32, mask: Option<&[f32]>, cover: Option<&[f32]>) {
    let top = top.as_raw();
    img.as_mut().par_chunks_exact_mut(3).enumerate().for_each(|(i, p)| {
        let k = opacity * mask.map_or(1., |m| m[i]) * cover.map_or(1., |c| c[i]);
        if k <= 0. {
            return;
        }
        let a = [p[0], p[1], p[2]].map(|v| (v / FULL).clamp(0., 1.));
        let b = [top[3 * i], top[3 * i + 1], top[3 * i + 2]].map(|v| (v / FULL).clamp(0., 1.));
        let r = blend_px(mode, a, b);
        for c in 0..3 {
            p[c] = limit((a[c] + (r[c] - a[c]) * k) * FULL);
        }
    });
}

/// Composite every visible layer over `img`, bottom first. An image layer
/// whose photo is missing from `sources` is skipped.
pub(crate) fn apply(img: &mut Work, settings: &Value, inspect: i32, sources: &Sources) -> Result<()> {
    if is_noop(settings, inspect) {
        return Ok(());
    }
    let all = layers(settings);
    let view = (VIEW..VIEW + all.len() as i32)
        .contains(&inspect)
        .then(|| (inspect - VIEW) as usize);
    let base = img.clone();
    let print = fingerprint(&base);
    let (w, h) = img.dimensions();
    for (i, l) in all.iter().enumerate() {
        if view == Some(i) {
            let mask = layer_mask(&base, print, &l["mask"])?;
            img.as_mut().par_chunks_exact_mut(3).enumerate().for_each(|(j, p)| {
                let a = 0.55 * mask.as_ref().map_or(1., |m| m[j]);
                for (c, red) in [FULL, 7500., 7500.].into_iter().enumerate() {
                    p[c] = limit(p[c] * (1. - a) + red * a);
                }
            });
            continue;
        }
        let opacity = number(l, "opacity", 0., 100., 100.) as f32 / 100.;
        if flag(l, "hidden") || opacity <= 0. {
            continue;
        }
        let (top, cover) = match l["kind"].as_str().unwrap_or_default() {
            "adjust" => {
                let mut top = img.clone();
                adjust(&mut top, &l["adjust"])?;
                (top, None)
            }
            "fill" => (fill(w, h, &l["fill"]), None),
            "image" => {
                let Some(src) = l["image"]["asset"].as_str().and_then(|id| sources.get(id)) else {
                    continue;
                };
                if src.width() == 0 || src.height() == 0 {
                    continue;
                }
                let (top, cover) = place(w, h, src, &l["image"]);
                (top, Some(cover))
            }
            _ => continue,
        };
        let mask = layer_mask(&base, print, &l["mask"])?;
        let mode = l["blend"].as_str().unwrap_or("normal");
        composite(
            img,
            &top,
            mode,
            opacity,
            mask.as_deref().map(Vec::as_slice),
            cover.as_deref(),
        );
    }
    Ok(())
}

/// Move the editor's earlier masks (each with its own adjustments) into
/// adjustment layers that look the same. Returns None when there are none.
pub fn layers_from_masks(settings: &Value) -> Option<Vec<Value>> {
    let masks = settings["masks"].as_array().filter(|m| !m.is_empty())?;
    const LOCAL: [&str; 7] = [
        "exposure",
        "contrast",
        "temp",
        "saturation",
        "glow",
        "glowStyle",
        "radius",
    ];
    Some(
        masks
            .iter()
            .take(MAX_LAYERS)
            .enumerate()
            .map(|(i, m)| {
                let mut part = m.clone();
                let mut adjust = serde_json::Map::new();
                if let Some(obj) = part.as_object_mut() {
                    for k in LOCAL {
                        if let Some(v) = obj.remove(k) {
                            adjust.insert(k.into(), v);
                        }
                    }
                    obj.remove("amount");
                    obj.remove("hidden");
                }
                json!({
                    "id": format!("m{}", i + 1),
                    "kind": "adjust",
                    "hidden": flag(m, "hidden"),
                    "opacity": number(m, "amount", 0., 100., 100.),
                    "blend": "normal",
                    "mask": {"parts": [part]},
                    "adjust": adjust,
                })
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: u32, h: u32, f: impl Fn(u32, u32) -> [f32; 3]) -> Work {
        let mut img = Work::new(w, h);
        for (x, y, p) in img.enumerate_pixels_mut() {
            p.0 = f(x, y).map(|v| v * FULL);
        }
        img
    }

    #[test]
    fn validation() {
        let ok = json!([{"kind":"adjust","opacity":50,"blend":"soft-light","adjust":{"exposure":1,"curve":[[0,0],[1,1]]},
            "mask":{"invert":true,"parts":[{"kind":"rect","op":"add","box":[0,0,0.5,0.5]}]}},
            {"kind":"fill","fill":{"color":"#ff8000","color2":"#000000","angle":45}},
            {"kind":"image","image":{"asset":"abc","scale":1.2,"x":0.1}}]);
        validate_layers(&ok).unwrap();
        for bad in [
            json!([{"kind":"paint"}]),
            json!([{"kind":"adjust","blend":"dissolve"}]),
            json!([{"kind":"adjust","adjust":{"exposure":9}}]),
            json!([{"kind":"fill","fill":{"color":"red"}}]),
            json!([{"kind":"adjust","mask":{"parts":[{"kind":"nope"}]}}]),
            json!([{"kind":"adjust","extra":1}]),
        ] {
            assert!(validate_layers(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn adjust_layer_with_mask() {
        let mut img = frame(20, 10, |_, _| [0.4; 3]);
        let s = json!({"layers":[{"kind":"adjust","adjust":{"exposure":2.2},
            "mask":{"parts":[{"kind":"rect","box":[0,0,0.5,1],"feather":0}]}}]});
        apply(&mut img, &s, -1, &Sources::new()).unwrap();
        let left = img.get_pixel(2, 5).0[0] / FULL;
        let right = img.get_pixel(17, 5).0[0] / FULL;
        assert!(left > 0.7, "{left}");
        assert!((right - 0.4).abs() < 1e-3, "{right}");
    }

    #[test]
    fn subtract_and_intersect() {
        let img = frame(20, 20, |_, _| [0.5; 3]);
        let m = json!({"parts":[{"kind":"rect","box":[0,0,1,1],"feather":0},
            {"kind":"rect","op":"subtract","box":[0,0,0.5,1],"feather":0}]});
        let a = layer_mask(&img, 1, &m).unwrap().unwrap();
        assert!(a[20 * 10 + 2] < 0.01 && a[20 * 10 + 17] > 0.99);
        let m = json!({"parts":[{"kind":"rect","box":[0,0,0.5,1],"feather":0},
            {"kind":"rect","op":"intersect","box":[0,0,1,0.5],"feather":0}]});
        let a = layer_mask(&img, 1, &m).unwrap().unwrap();
        assert!(a[20 * 2 + 2] > 0.99 && a[20 * 17 + 2] < 0.01 && a[20 * 2 + 17] < 0.01);
    }

    #[test]
    fn blend_modes() {
        let a = [0.5, 0.2, 0.8];
        let b = [0.4, 0.6, 0.1];
        assert_eq!(blend_px("normal", a, b), b);
        let m = blend_px("multiply", a, b);
        assert!((m[0] - 0.2).abs() < 1e-6);
        let s = blend_px("screen", a, b);
        assert!((s[0] - 0.7).abs() < 1e-6);
        for mode in BLENDS {
            let r = blend_px(mode, a, b);
            assert!(r.iter().all(|v| (-1e-4..=1.0001).contains(v)), "{mode} {r:?}");
        }
        let l = blend_px("luminosity", a, b);
        assert!((lum(l) - lum(b)).abs() < 1e-4);
    }

    #[test]
    fn fill_and_opacity() {
        let mut img = frame(10, 10, |_, _| [0.; 3]);
        let s = json!({"layers":[{"kind":"fill","opacity":50,"fill":{"color":"#ffffff"}}]});
        apply(&mut img, &s, -1, &Sources::new()).unwrap();
        assert!((img.get_pixel(3, 3).0[1] / FULL - 0.5).abs() < 1e-3);
        let g = fill(10, 1, &json!({"color":"#000000","color2":"#ffffff","angle":0}));
        assert!(g.get_pixel(0, 0).0[0] < g.get_pixel(9, 0).0[0]);
    }

    #[test]
    fn image_layer_covers_and_moves() {
        let mut src = Rgb16Image::new(4, 2);
        for p in src.pixels_mut() {
            p.0 = [65535, 0, 0];
        }
        let mut sources = Sources::new();
        sources.insert("sky".into(), src);
        let mut img = frame(8, 8, |_, _| [0.; 3]);
        let s = json!({"layers":[{"kind":"image","image":{"asset":"sky"}}]});
        apply(&mut img, &s, -1, &sources).unwrap();
        assert!(img.pixels().all(|p| p.0[0] > 0.99 * FULL));
        let mut img = frame(8, 8, |_, _| [0.; 3]);
        let s = json!({"layers":[{"kind":"image","image":{"asset":"sky","scale":0.5,"x":0.25}}]});
        apply(&mut img, &s, -1, &sources).unwrap();
        assert!(img.get_pixel(0, 4).0[0] < 0.01 * FULL);
        assert!(img.get_pixel(6, 4).0[0] > 0.99 * FULL);
        // A missing photo leaves the canvas as it was.
        let mut img = frame(8, 8, |_, _| [0.; 3]);
        apply(
            &mut img,
            &json!({"layers":[{"kind":"image","image":{"asset":"gone"}}]}),
            -1,
            &Sources::new(),
        )
        .unwrap();
        assert!(img.pixels().all(|p| p.0[0] == 0.));
    }

    #[test]
    fn masks_become_matching_layers() {
        let s = json!({"masks":[{"kind":"radial","x":0.5,"y":0.5,"r":0.3,"feather":40,"exposure":1,"saturation":-20,"amount":80}]});
        let layers = layers_from_masks(&s).unwrap();
        validate_layers(&Value::Array(layers.clone())).unwrap();
        let mut a = frame(30, 20, |x, _| [x as f32 / 40., 0.3, 0.6]);
        let mut b = a.clone();
        crate::effects::apply_masks(&mut a, &s, -1).unwrap();
        apply(&mut b, &json!({"layers": layers}), -1, &Sources::new()).unwrap();
        for (x, y) in a.as_raw().iter().zip(b.as_raw()) {
            assert!((x - y).abs() < 2., "{x} {y}");
        }
    }
}
