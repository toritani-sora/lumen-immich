//! Layers composited over the developed photo, bottom first.
//!
//! Each layer has a kind (`adjust`, `effect`, `fill`, `image`, `text`, `shape`,
//! `paint`, `reshape` or `group`), an opacity, a blend mode and an optional mask. A mask is built from parts, each
//! one of the mask kinds the editor already knows (AI selections, gradients,
//! brush, selection tools), combined in order by adding, subtracting or
//! intersecting.
//!
//! A group stands above its layers in the list; they name it as `parent`. A
//! layer with `clip` only shows where the layer below it does. `style` draws
//! shadows and lines around what a layer covers, and `blendIf` hides a layer
//! where it or the picture below is too dark or too bright.
//!
//! Every mask samples the photo as it was before the first layer, so the order
//! of layers never changes what a mask selects, and a mask that has not
//! changed is reused between renders.
use crate::{
    Rgb16Image,
    draw::{self, Sheet},
    effects::{FULL, Glow, Work, curves, limit, mask_map},
    fx::{self, Shape},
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
pub const MAX_LAYERS: usize = 60;
pub const MAX_PARTS: usize = 8;
/// Groups inside groups, at most.
const MAX_DEPTH: usize = 8;

/// How a layer mixes with the picture below. The names are in the catalogue.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Blend {
    Normal,
    Dissolve,
    Darken,
    Multiply,
    ColorBurn,
    LinearBurn,
    DarkerColor,
    Lighten,
    Screen,
    ColorDodge,
    LinearDodge,
    LighterColor,
    Overlay,
    SoftLight,
    HardLight,
    VividLight,
    LinearLight,
    PinLight,
    HardMix,
    Difference,
    Exclusion,
    Subtract,
    Divide,
    Hue,
    Saturation,
    Color,
    Luminosity,
}
impl Blend {
    pub(crate) fn named(name: &str) -> Self {
        use Blend::*;
        match name {
            "dissolve" => Dissolve,
            "darken" => Darken,
            "multiply" => Multiply,
            "color-burn" => ColorBurn,
            "linear-burn" => LinearBurn,
            "darker-color" => DarkerColor,
            "lighten" => Lighten,
            "screen" => Screen,
            "color-dodge" => ColorDodge,
            "linear-dodge" => LinearDodge,
            "lighter-color" => LighterColor,
            "overlay" => Overlay,
            "soft-light" => SoftLight,
            "hard-light" => HardLight,
            "vivid-light" => VividLight,
            "linear-light" => LinearLight,
            "pin-light" => PinLight,
            "hard-mix" => HardMix,
            "difference" => Difference,
            "exclusion" => Exclusion,
            "subtract" => Subtract,
            "divide" => Divide,
            "hue" => Hue,
            "saturation" => Saturation,
            "color" => Color,
            "luminosity" => Luminosity,
            _ => Normal,
        }
    }
}
/// Mask kinds a part may use: the same as the editor's masks.
pub const PART_KINDS: [&str; 32] = [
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
    "ellipse",
    "polygon",
    "magnetic",
    "color",
    "focus",
    "text",
    "path",
    "channel",
    "saved",
];
/// The channels a mask part can be made of.
pub const CHANNELS: [&str; 7] = ["luma", "red", "green", "blue", "hue", "saturation", "value"];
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

/// The asset name of the photo itself, as it is below its layers: a layer can
/// hold a piece of it that is moved, bent or repeated.
pub const OWN: &str = "@base";

/// Decoded pixels of other photos, keyed by the asset id an image layer names.
pub type Sources = HashMap<String, Rgb16Image>;

fn layers(settings: &Value) -> &[Value] {
    settings["layers"]
        .as_array()
        .map(|l| &l[..l.len().min(MAX_LAYERS)])
        .unwrap_or_default()
}

/// The photos that layers reference (placed images, effects that compare with
/// another photo), so the caller can supply them.
pub fn image_assets(settings: &Value) -> Vec<String> {
    let mut ids: Vec<String> = layers(settings)
        .iter()
        .filter(|l| !flag(l, "hidden"))
        .filter_map(|l| match l["kind"].as_str()? {
            "image" => l["image"]["asset"].as_str(),
            "effect" => l["effect"]["asset"].as_str(),
            _ => None,
        })
        .filter(|id| *id != OWN)
        .map(str::to_owned)
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// True when layers change no pixels.
pub fn is_noop(settings: &Value, inspect: i32) -> bool {
    let all = layers(settings);
    !(VIEW..VIEW + all.len() as i32).contains(&inspect)
        && all.iter().all(|l| {
            flag(l, "hidden") || l["kind"] == "group" || number(l, "opacity", 0., 100., 100.) <= 0.
        })
}

/// Check stored layers: kinds, ranges and sizes. Unknown keys are refused.
pub fn validate_layers(v: &Value) -> Result<()> {
    const BAD: &str = "レイヤーの設定が無効です。";
    let list = v.as_array();
    ensure!(list.is_some_and(|l| l.len() <= MAX_LAYERS), "{BAD}");
    let num = |x: &Value, lo: f64, hi: f64| x.as_f64().is_some_and(|n| (lo..=hi).contains(&n));
    for l in list.into_iter().flatten() {
        let Some(fields) = l.as_object() else {
            bail!("{BAD}")
        };
        let kind = l["kind"].as_str().unwrap_or_default();
        ensure!(
            matches!(
                kind,
                "adjust"
                    | "effect"
                    | "fill"
                    | "image"
                    | "group"
                    | "text"
                    | "shape"
                    | "paint"
                    | "reshape"
            ),
            "{BAD}"
        );
        for (k, x) in fields {
            let ok = match k.as_str() {
                "kind" => true,
                "id" | "name" | "parent" => x.as_str().is_some_and(|s| s.chars().count() <= 80),
                "hidden" | "clip" | "closed" | "locked" => x.is_boolean(),
                "label" => x.as_u64().is_some_and(|n| n <= 8),
                "opacity" | "fillOpacity" => num(x, 0., 100.),
                "blend" => x.as_str().is_some_and(|b| {
                    fx::blends().iter().any(|m| m == b) || b == "pass" && kind == "group"
                }),
                "mask" => x.is_null() || valid_mask(x),
                "blendIf" => valid_blend_if(x),
                "style" => fx::valid_style(x),
                "adjust" => kind == "adjust" && valid_adjust(x),
                "effect" => kind == "effect" && fx::valid_effect(x),
                "fill" => kind == "fill" && draw::valid_ink(x),
                "text" => kind == "text" && draw::text::valid(x),
                "shape" => kind == "shape" && draw::shape::valid(x),
                "paint" => kind == "paint" && draw::paint::valid(x),
                "reshape" => kind == "reshape" && draw::reshape::valid(x),
                "image" => kind == "image" && valid_image(x),
                _ => false,
            };
            ensure!(ok, "{BAD}");
        }
    }
    Ok(())
}

fn valid_blend_if(v: &Value) -> bool {
    v.as_object().is_some_and(|fields| {
        fields.iter().all(|(k, x)| match k.as_str() {
            "channel" => matches!(x.as_str(), Some("gray" | "red" | "green" | "blue")),
            "thisLow" | "thisHigh" | "underLow" | "underHigh" | "soft" => {
                x.as_f64().is_some_and(|n| (0. ..=255.).contains(&n))
            }
            _ => false,
        })
    })
}

fn valid_adjust(v: &Value) -> bool {
    v.as_object().is_some_and(|fields| {
        fields.iter().all(|(k, x)| match k.as_str() {
            "curve" | "redCurve" | "greenCurve" | "blueCurve" => x.as_array().is_some_and(|p| {
                p.len() <= crate::tone_curve::MAX_KNOTS
                    && p.iter().all(|q| {
                        q.as_array().is_some_and(|q| {
                            q.len() == 2
                                && q.iter()
                                    .all(|n| n.as_f64().is_some_and(|n| (0. ..=1.).contains(&n)))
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

fn valid_image(v: &Value) -> bool {
    v.as_object().is_some_and(|fields| {
        fields.iter().all(|(k, x)| match k.as_str() {
            "asset" => x.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 200),
            "name" => x.as_str().is_some_and(|s| s.chars().count() <= 200),
            "x" | "y" => x.as_f64().is_some_and(|n| (-2. ..=2.).contains(&n)),
            "scale" => x.as_f64().is_some_and(|n| (0.05..=10.).contains(&n)),
            "angle" => x.as_f64().is_some_and(|n| (-180. ..=180.).contains(&n)),
            "flip" => x.is_boolean(),
            "warp" => draw::warp::valid(x),
            // What is cut out of the photo, in its own coordinates.
            "cut" => valid_mask(x),
            "pick" => matches!(x.as_str(), Some("sharp" | "light" | "dark")),
            _ => false,
        })
    })
}

/// Check layer comps: `[{name, layers}]`.
pub fn validate_comps(v: &Value) -> Result<()> {
    let ok = v.as_array().is_some_and(|l| {
        l.len() <= 24
            && l.iter().all(|c| {
                c.as_object().is_some_and(|o| {
                    o.iter().all(|(k, x)| match k.as_str() {
                        "name" => x.as_str().is_some_and(|s| s.chars().count() <= 80),
                        "layers" => validate_layers(x).is_ok(),
                        _ => false,
                    })
                })
            })
    });
    ensure!(ok, "レイヤーカンプが無効です。");
    Ok(())
}

/// Check the marks set on a photo: `[{kind, x, y, x2, y2, text}]`. They are
/// shown while editing and never drawn into the picture.
pub fn validate_notes(v: &Value) -> Result<()> {
    let ok = v.as_array().is_some_and(|l| {
        l.len() <= 500
            && l.iter().all(|n| {
                n.as_object().is_some_and(|o| {
                    o.iter().all(|(k, x)| match k.as_str() {
                        "kind" => matches!(x.as_str(), Some("note" | "count" | "sample" | "ruler")),
                        "x" | "y" | "x2" | "y2" => {
                            x.as_f64().is_some_and(|n| (0. ..=1.).contains(&n))
                        }
                        "text" => x.as_str().is_some_and(|s| s.chars().count() <= 1000),
                        _ => false,
                    })
                })
            })
    });
    ensure!(ok, "注釈の設定が無効です。");
    Ok(())
}

/// Check saved selections: `[{id, name, mask}]`.
pub fn validate_saved(v: &Value) -> Result<()> {
    let ok = v.as_array().is_some_and(|l| {
        l.len() <= 24
            && l.iter().all(|s| {
                s.as_object().is_some_and(|o| {
                    o.iter().all(|(k, x)| match k.as_str() {
                        "id" | "name" => x.as_str().is_some_and(|s| s.chars().count() <= 80),
                        "mask" => valid_mask(x),
                        _ => false,
                    })
                })
            })
    });
    ensure!(ok, "保存した選択範囲が無効です。");
    Ok(())
}

fn valid_mask(v: &Value) -> bool {
    let Some(fields) = v.as_object() else {
        return false;
    };
    fields.iter().all(|(k, x)| match k.as_str() {
        "invert" => x.is_boolean(),
        "feather" | "refine" | "density" | "smooth" | "border" | "clean" => {
            x.as_f64().is_some_and(|n| (0. ..=100.).contains(&n))
        }
        "grow" => x.as_f64().is_some_and(|n| (-100. ..=100.).contains(&n)),
        "parts" => x.as_array().is_some_and(|parts| {
            parts.len() <= MAX_PARTS
                && parts.iter().all(|p| {
                    p.as_object().is_some_and(|f| {
                        PART_KINDS.contains(&p["kind"].as_str().unwrap_or_default())
                            && matches!(
                                p["op"].as_str(),
                                None | Some("add" | "subtract" | "intersect")
                            )
                            && f.iter().all(|(k, x)| match k.as_str() {
                                "text" => draw::text::valid(x),
                                "shape" => draw::shape::valid(x),
                                _ => x.to_string().len() <= 2_000_000,
                            })
                    })
                })
        }),
        _ => false,
    })
}

/// "#rrggbb" as 16-bit channel values.
pub(crate) fn hex(s: &str) -> Option<[f32; 3]> {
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
        "brush"
            | "linear"
            | "radial"
            | "rect"
            | "lasso"
            | "all"
            | "ellipse"
            | "polygon"
            | "text"
            | "path"
    )
}

/// One channel of the picture as a mask, between a darkest and a brightest
/// value.
fn channel(img: &Work, p: &Value) -> Vec<f32> {
    let kind = CHANNELS
        .iter()
        .position(|c| p["channel"] == *c)
        .unwrap_or(0);
    let low = number(p, "low", 0., 255., 0.) as f32 / 255.;
    let high = (number(p, "high", 0., 255., 255.) as f32 / 255.).max(low + 1. / 255.);
    let mid = number(p, "gamma", 0.1, 9.9, 1.) as f32;
    img.as_raw()
        .par_chunks_exact(3)
        .map(|c| {
            let c = [c[0], c[1], c[2]].map(|v| (v / FULL).clamp(0., 1.));
            let v = match kind {
                0 => lum(c),
                1..=3 => c[kind - 1],
                4 => fx::tools::to_hsl(c)[0] / 360.,
                5 => fx::tools::to_hsl(c)[1],
                _ => c[0].max(c[1]).max(c[2]),
            };
            ((v - low) / (high - low)).clamp(0., 1.).powf(1. / mid)
        })
        .collect()
}

fn stored<'a>(saved: &'a [Value], part: &Value) -> Option<&'a Value> {
    saved
        .iter()
        .find(|s| s["id"].is_string() && s["id"] == part["id"])
        .map(|s| &s["mask"])
}

/// The combined mask of one layer, or None when it covers everything.
/// `saved` holds the selections that parts can name.
fn layer_mask(
    base: &Work,
    print: u64,
    mask: &Value,
    saved: &[Value],
) -> Result<Option<Arc<Vec<f32>>>> {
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
        for p in parts.iter().filter(|p| p["kind"] == "saved") {
            stored(saved, p).map(Value::to_string).hash(&mut h);
        }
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
    let mut alpha: Vec<f32> = vec![
        if parts.is_empty() || !first_add {
            1.
        } else {
            0.
        };
        w * h
    ];
    for p in parts {
        let part = match p["kind"].as_str() {
            Some("all") => vec![1.; w * h],
            Some("text") => draw::text::cover(&p["text"], w, h),
            Some("path") => draw::shape::cover(&p["shape"], w, h),
            Some("channel") => channel(base, p),
            Some("saved") => match stored(saved, p) {
                // A saved selection cannot be made of saved ones.
                Some(m) => {
                    layer_mask(base, print, m, &[])?.map_or_else(|| vec![1.; w * h], |m| m.to_vec())
                }
                None => vec![0.; w * h],
            },
            _ => mask_map(base, p)?,
        };
        let op = p["op"].as_str().unwrap_or("add");
        alpha
            .par_iter_mut()
            .zip(part.par_iter())
            .for_each(|(a, &b)| {
                let v = *a;
                *a = match op {
                    "subtract" => v.min(1. - b),
                    "intersect" => v.min(b),
                    _ => v.max(b),
                }
            });
    }
    crate::selection::reshape(w, h, &mut alpha, mask);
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
    img.as_mut()
        .par_chunks_exact_mut(3)
        .enumerate()
        .for_each(|(i, p)| {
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
                let chroma = if hi > 0. {
                    ((hi - lo) / hi).clamp(0., 1.)
                } else {
                    0.
                };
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

/// A sheet's pixels as a picture, and what they cover.
fn sheet(s: &Sheet) -> (Work, Vec<f32>) {
    let data =
        s.px.par_iter()
            .flat_map_iter(|c| c.map(|v| v * FULL))
            .collect();
    let img = Work::from_raw(s.w as u32, s.h as u32, data).expect("same dimensions");
    (img, s.a.clone())
}

/// At soft edges of a mask, take the colour from where the layer is whole:
/// it removes the colour of an old background from hair and outlines.
fn clean(top: &mut Work, cover: &[f32], k: f32) {
    let (w, h) = (top.width() as usize, top.height() as usize);
    let sigma = (w.max(h) as f32 * 0.004).max(1.);
    let raw = top.as_raw();
    let inside = crate::blur::Field::new(w, h, sigma, |i| {
        let a = smooth(0.9, 1., cover[i]) + 1e-5;
        [raw[3 * i] * a, raw[3 * i + 1] * a, raw[3 * i + 2] * a, a]
    });
    top.as_mut()
        .par_chunks_exact_mut(3)
        .enumerate()
        .for_each(|(i, p)| {
            if cover[i] > 0. && cover[i] < 0.99 {
                let [r, g, b, a] = inside.sample(i);
                // Far from anything whole there is nothing to take.
                let k = k * (a / 0.02).min(1.);
                for (p, c) in p.iter_mut().zip([r, g, b]) {
                    *p += (c / a - *p) * k;
                }
            }
        });
}

fn narrow(img: &Work) -> Rgb16Image {
    let data = img
        .as_raw()
        .par_iter()
        .map(|v| limit(*v).round() as u16)
        .collect();
    Rgb16Image::from_raw(img.width(), img.height(), data).expect("same dimensions")
}
fn widen(img: &Rgb16Image) -> Work {
    let data = img.as_raw().par_iter().map(|v| f32::from(*v)).collect();
    Work::from_raw(img.width(), img.height(), data).expect("same dimensions")
}

/// 自動合成: keep a placed photo only where it is sharper, lighter or darker
/// than the picture below.
fn chosen(under: &Work, top: &Work, cover: &mut [f32], pick: &str) {
    let (a, b) = (fx::picture(under), fx::picture(top));
    let long = a.long();
    let better = if pick == "sharp" {
        let detail = |p: &fx::tools::Pic| {
            let g = p.gray();
            let soft = g.blur((long * 0.0008).max(0.7));
            let v: Vec<f32> =
                g.v.iter()
                    .zip(&soft.v)
                    .map(|(a, b)| (a - b).abs())
                    .collect();
            fx::tools::Map { v, ..g }.blur(long * 0.004)
        };
        let (x, y) = (detail(&a), detail(&b));
        let v =
            x.v.iter()
                .zip(&y.v)
                .map(|(x, y)| smooth(0.42, 0.58, y / (x + y + 1e-6)));
        fx::tools::Map {
            w: a.w,
            h: a.h,
            v: v.collect(),
        }
        .blur(long * 0.0015)
    } else {
        let k = if pick == "light" { 1. } else { -1. };
        let (x, y) = (a.gray(), b.gray());
        let v =
            x.v.iter()
                .zip(&y.v)
                .map(|(x, y)| smooth(-0.02, 0.02, (y - x) * k));
        fx::tools::Map {
            w: a.w,
            h: a.h,
            v: v.collect(),
        }
        .blur(0.6)
    };
    cover
        .par_iter_mut()
        .zip(&better.v)
        .for_each(|(c, k)| *c *= k);
}

/// Another photo placed over the canvas: at scale 1 it covers the canvas,
/// centred, offset by x and y in canvas widths and heights. Returns the
/// pixels and how much of each canvas pixel the photo covers.
fn place(w: u32, h: u32, src: &Rgb16Image, alpha: Option<&[f32]>, g: &Value) -> (Work, Vec<f32>) {
    let (sw, sh) = (src.width() as f32, src.height() as f32);
    let (wf, hf) = (w as f32, h as f32);
    let cover = (wf / sw).max(hf / sh) * number(g, "scale", 0.05, 10., 1.) as f32;
    let cx = (0.5 + number(g, "x", -2., 2., 0.) as f32) * wf;
    let cy = (0.5 + number(g, "y", -2., 2., 0.) as f32) * hf;
    let (sn, cs) = (number(g, "angle", -180., 180., 0.) as f32)
        .to_radians()
        .sin_cos();
    let flip = flag(g, "flip");
    if let Some(warp) = draw::warp::Warp::new(&g["warp"]) {
        let pic = fx::frame(src);
        let place = draw::warp::Place {
            cx,
            cy,
            w: sw * cover,
            h: sh * cover,
            turn: (sn, cs),
            flip: (flip, false),
            warp: Some(warp),
        };
        // A photo made much smaller is softened first, or it would flicker.
        let pic = if cover < 0.6 {
            pic.blur(0.35 / cover)
        } else {
            pic
        };
        let (wide, tall) = (w as usize, h as usize);
        let size = (place.w, place.h);
        let to = |u: f32, v: f32| place.point((u - 0.5) * place.w, (v - 0.5) * place.h);
        let (px, mut a) = draw::warp::drape(wide, tall, size, to, |u, v| pic.fine(u * sw, v * sh));
        if let Some(alpha) = alpha {
            let cut = fx::tools::Map {
                w: src.width() as usize,
                h: src.height() as usize,
                v: alpha.to_vec(),
            };
            let (own, _) =
                draw::warp::drape(wide, tall, size, to, |u, v| [cut.at(u * sw, v * sh); 3]);
            a.par_iter_mut().zip(&own).for_each(|(a, c)| *a *= c[0]);
        }
        return sheet(&Sheet {
            w: w as usize,
            h: h as usize,
            px,
            a,
        });
    }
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
            if let Some(alpha) = alpha {
                let row = src.width() as usize;
                let top = alpha[y0 * row + x0] * (1. - tx) + alpha[y0 * row + x1] * tx;
                let bottom = alpha[y1 * row + x0] * (1. - tx) + alpha[y1 * row + x1] * tx;
                *a *= top * (1. - ty) + bottom * ty;
            }
            for (c, p) in p.iter_mut().enumerate() {
                let top = at(x0, y0, c) * (1. - tx) + at(x1, y0, c) * tx;
                let bottom = at(x0, y1, c) * (1. - tx) + at(x1, y1, c) * tx;
                *p = top * (1. - ty) + bottom * ty;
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

/// The usual compositing formulas on 0..1 values: `a` below, `b` the layer.
pub(crate) fn blend_px(mode: Blend, a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    use Blend::*;
    #[inline(always)]
    fn each(a: [f32; 3], b: [f32; 3], f: impl Fn(f32, f32) -> f32) -> [f32; 3] {
        [f(a[0], b[0]), f(a[1], b[1]), f(a[2], b[2])]
    }
    let hard = |a: f32, b: f32| {
        if b <= 0.5 {
            a * 2. * b
        } else {
            let s = 2. * b - 1.;
            a + s - a * s
        }
    };
    let burn = |a: f32, b: f32| {
        if a >= 1. {
            1.
        } else if b <= 0. {
            0.
        } else {
            1. - ((1. - a) / b).min(1.)
        }
    };
    let dodge = |a: f32, b: f32| {
        if a <= 0. {
            0.
        } else if b >= 1. {
            1.
        } else {
            (a / (1. - b)).min(1.)
        }
    };
    let vivid = |a: f32, b: f32| {
        if b <= 0.5 {
            burn(a, 2. * b)
        } else {
            dodge(a, 2. * b - 1.)
        }
    };
    match mode {
        Normal | Dissolve => b,
        Multiply => each(a, b, |a, b| a * b),
        Screen => each(a, b, |a, b| a + b - a * b),
        Overlay => each(a, b, |a, b| hard(b, a)),
        HardLight => each(a, b, hard),
        SoftLight => each(a, b, |a, b| {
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
        Darken => each(a, b, f32::min),
        Lighten => each(a, b, f32::max),
        DarkerColor => {
            if lum(a) <= lum(b) {
                a
            } else {
                b
            }
        }
        LighterColor => {
            if lum(a) >= lum(b) {
                a
            } else {
                b
            }
        }
        ColorBurn => each(a, b, burn),
        ColorDodge => each(a, b, dodge),
        LinearBurn => each(a, b, |a, b| (a + b - 1.).max(0.)),
        LinearDodge => each(a, b, |a, b| (a + b).min(1.)),
        VividLight => each(a, b, vivid),
        LinearLight => each(a, b, |a, b| (a + 2. * b - 1.).clamp(0., 1.)),
        PinLight => each(a, b, |a, b| {
            if b <= 0.5 {
                a.min(2. * b)
            } else {
                a.max(2. * b - 1.)
            }
        }),
        HardMix => each(a, b, |a, b| f32::from(vivid(a, b) >= 0.5)),
        Difference => each(a, b, |a, b| (a - b).abs()),
        Exclusion => each(a, b, |a, b| a + b - 2. * a * b),
        Subtract => each(a, b, |a, b| (a - b).max(0.)),
        Divide => each(a, b, |a, b| {
            if b <= 0. {
                f32::from(a > 0.)
            } else {
                (a / b).min(1.)
            }
        }),
        Hue => set_lum(set_sat(b, sat_of(a)), lum(a)),
        Saturation => set_lum(set_sat(a, sat_of(b)), lum(a)),
        Color => set_lum(b, lum(a)),
        Luminosity => set_lum(a, lum(b)),
    }
}

/// The part of a layer that `blendIf` leaves, from the brightness of the
/// layer and of the picture below.
struct BlendIf {
    channel: usize,
    this: [f32; 2],
    under: [f32; 2],
    soft: f32,
}
impl BlendIf {
    fn new(v: &Value) -> Option<Self> {
        let n = |k: &str, def: f64| number(v, k, 0., 255., def) as f32 / 255.;
        let out = BlendIf {
            channel: match v["channel"].as_str() {
                Some("red") => 0,
                Some("green") => 1,
                Some("blue") => 2,
                _ => 3,
            },
            this: [n("thisLow", 0.), n("thisHigh", 255.)],
            under: [n("underLow", 0.), n("underHigh", 255.)],
            soft: n("soft", 20.).max(1. / 255.),
        };
        (out.this != [0., 1.] || out.under != [0., 1.]).then_some(out)
    }
    fn keep(&self, under: [f32; 3], this: [f32; 3]) -> f32 {
        let band = |c: [f32; 3], [low, high]: [f32; 2]| {
            let v = if self.channel == 3 {
                lum(c)
            } else {
                c[self.channel]
            };
            let up = if low > 0. {
                smooth(low - self.soft, low, v)
            } else {
                1.
            };
            let down = if high < 1. {
                1. - smooth(high, high + self.soft, v)
            } else {
                1.
            };
            up * down
        };
        band(this, self.this) * band(under, self.under)
    }
}

fn composite(
    img: &mut Work,
    top: &Work,
    mode: Blend,
    opacity: f32,
    cover: Option<&[f32]>,
    only: Option<&BlendIf>,
) {
    let top = top.as_raw();
    let w = img.width() as usize;
    img.as_mut()
        .par_chunks_exact_mut(3)
        .enumerate()
        .for_each(|(i, p)| {
            let mut k = opacity * cover.map_or(1., |c| c[i]);
            if k <= 0. {
                return;
            }
            let a = [p[0], p[1], p[2]].map(|v| (v / FULL).clamp(0., 1.));
            let b = [top[3 * i], top[3 * i + 1], top[3 * i + 2]].map(|v| (v / FULL).clamp(0., 1.));
            if let Some(only) = only {
                k *= only.keep(a, b);
            }
            if mode == Blend::Dissolve {
                // Whole pixels, scattered as densely as the layer is strong.
                k = f32::from(fx::tools::hash((i % w) as i32, (i / w) as i32, 4241) < k);
            }
            let r = blend_px(mode, a, b);
            for c in 0..3 {
                p[c] = limit((a[c] + (r[c] - a[c]) * k) * FULL);
            }
        });
}

/// What every layer needs while the list is worked through.
struct Stack<'a> {
    all: &'a [Value],
    /// The photo before the first layer, which masks sample.
    base: &'a Work,
    print: u64,
    sources: &'a Sources,
    view: Option<usize>,
    saved: &'a [Value],
}

impl Stack<'_> {
    /// The layers directly inside `parent`; at the top also those whose group
    /// is gone.
    fn inside(&self, parent: Option<&str>) -> Vec<usize> {
        let group = |id: &str| {
            self.all
                .iter()
                .any(|l| l["kind"] == "group" && l["id"] == id)
        };
        (0..self.all.len())
            .filter(|&i| {
                let l = &self.all[i];
                let own = l["parent"].as_str().filter(|p| group(p) && l["id"] != *p);
                own == parent
            })
            .collect()
    }

    fn mask(&self, i: usize) -> Result<Option<Arc<Vec<f32>>>> {
        layer_mask(self.base, self.print, &self.all[i]["mask"], self.saved)
    }

    /// The part of a placed photo that its cut-out keeps, and the photo with
    /// cleaned edges when that is asked for.
    #[allow(clippy::type_complexity)]
    fn cut(
        &self,
        src: &Rgb16Image,
        own: bool,
        cut: &Value,
    ) -> Result<Option<(Arc<Vec<f32>>, Option<Rgb16Image>)>> {
        if !cut.is_object() {
            return Ok(None);
        }
        let other;
        let (img, print) = if own {
            (self.base, self.print)
        } else {
            other = widen(src);
            (&other, fingerprint(&other))
        };
        let Some(alpha) = layer_mask(img, print, cut, self.saved)? else {
            return Ok(None);
        };
        let k = number(cut, "clean", 0., 100., 0.) as f32 / 100.;
        let neat = (k > 0.).then(|| {
            let mut neat = img.clone();
            clean(&mut neat, &alpha, k);
            narrow(&neat)
        });
        Ok(Some((alpha, neat)))
    }

    /// Lay the layers in `parent` over `img`, bottom first. `seen` collects
    /// how much of each pixel they cover, for a group that mixes as a whole;
    /// adjustments then only reach what the group itself has drawn.
    fn run(
        &self,
        img: &mut Work,
        parent: Option<&str>,
        mut seen: Option<&mut Vec<f32>>,
        depth: usize,
    ) -> Result<()> {
        let list = self.inside(parent);
        let n = (img.width() * img.height()) as usize;
        // What the last layer that is not clipped covers.
        let mut below: Option<Arc<Vec<f32>>> = None;
        let mut below_shown = true;
        for (at, &i) in list.iter().enumerate() {
            let l = &self.all[i];
            // Its mask is shown over the finished picture instead.
            if self.view == Some(i) {
                continue;
            }
            let clip = flag(l, "clip") && at > 0;
            let opacity = number(l, "opacity", 0., 100., 100.) as f32 / 100.;
            let hidden = flag(l, "hidden") || opacity <= 0.;
            if !clip {
                below = None;
                below_shown = !hidden;
            }
            if hidden || clip && !below_shown {
                continue;
            }
            let (width, height) = img.dimensions();
            let mut drawn: Option<Vec<f32>> = None;
            let mut mode = Blend::named(l["blend"].as_str().unwrap_or("normal"));
            let mut adjusts = false;
            let mut top = match l["kind"].as_str().unwrap_or_default() {
                "adjust" => {
                    adjusts = true;
                    let mut top = img.clone();
                    adjust(&mut top, &l["adjust"])?;
                    top
                }
                "effect" => {
                    adjusts = true;
                    let Some(top) = fx::run(img, &l["effect"], self.sources)? else {
                        continue;
                    };
                    top
                }
                "fill" => {
                    let (top, cover) =
                        sheet(&draw::flood(width as usize, height as usize, &l["fill"]));
                    if cover.iter().any(|a| *a < 1.) {
                        drawn = Some(cover);
                    }
                    top
                }
                "text" | "shape" | "paint" => {
                    let (w, h) = (width as usize, height as usize);
                    let s = match l["kind"].as_str() {
                        Some("text") => Arc::new(draw::text::draw(&l["text"], w, h)),
                        Some("shape") => Arc::new(draw::shape::draw(&l["shape"], w, h)),
                        _ => {
                            let under = fx::picture(img);
                            let print = fingerprint(img);
                            if print == self.print {
                                draw::paint::draw(&l["paint"], &under, &under, print, print)?
                            } else {
                                let base = fx::picture(self.base);
                                draw::paint::draw(&l["paint"], &under, &base, print, self.print)?
                            }
                        }
                    };
                    let (top, cover) = sheet(&s);
                    drawn = Some(cover);
                    top
                }
                "reshape" => {
                    let Some((pic, cover)) = draw::reshape::draw(&l["reshape"], &fx::picture(img))
                    else {
                        continue;
                    };
                    adjusts = true;
                    drawn = cover;
                    fx::work(pic)?
                }
                "image" => {
                    let v = &l["image"];
                    let id = v["asset"].as_str().unwrap_or_default();
                    let own = (id == OWN).then(|| narrow(self.base));
                    let Some(src) = own.as_ref().or_else(|| self.sources.get(id)) else {
                        continue;
                    };
                    if src.width() == 0 || src.height() == 0 {
                        continue;
                    }
                    let (top, mut cover) = match self.cut(src, own.is_some(), &v["cut"])? {
                        Some((alpha, None)) => place(width, height, src, Some(&alpha), v),
                        Some((alpha, Some(src))) => place(width, height, &src, Some(&alpha), v),
                        None => place(width, height, src, None, v),
                    };
                    if let Some(pick) = v["pick"].as_str() {
                        chosen(img, &top, &mut cover, pick);
                    }
                    drawn = Some(cover);
                    top
                }
                "group" if depth < MAX_DEPTH => {
                    let mut top = img.clone();
                    if matches!(l["blend"].as_str(), None | Some("pass")) {
                        // Passing through: the group's layers mix one by one.
                        mode = Blend::Normal;
                        self.run(&mut top, l["id"].as_str(), None, depth + 1)?;
                    } else {
                        let mut cover = vec![0.; n];
                        self.run(&mut top, l["id"].as_str(), Some(&mut cover), depth + 1)?;
                        // Take the picture below out again to get the group's own colours.
                        let under = img.as_raw();
                        top.as_mut()
                            .par_chunks_exact_mut(3)
                            .enumerate()
                            .for_each(|(j, p)| {
                                let a = cover[j];
                                if a > 0.002 && a < 1. {
                                    for c in 0..3 {
                                        p[c] = limit((p[c] - under[3 * j + c] * (1. - a)) / a);
                                    }
                                }
                            });
                        drawn = Some(cover);
                    }
                    top
                }
                _ => continue,
            };
            // Where the layer is: its pixels, its mask, the layer it is clipped
            // to, and for adjustments what the group has drawn so far.
            let mut cover: Option<Arc<Vec<f32>>> = drawn.map(Arc::new);
            let mut limit_to = |m: &[f32]| {
                cover = Some(match cover.take() {
                    None => Arc::new(m.to_vec()),
                    Some(mut c) => {
                        Arc::make_mut(&mut c)
                            .par_iter_mut()
                            .zip(m.par_iter())
                            .for_each(|(a, b)| *a *= b);
                        c
                    }
                });
            };
            if let Some(m) = self.mask(i)? {
                let k = number(&l["mask"], "clean", 0., 100., 0.) as f32 / 100.;
                if k > 0. {
                    clean(&mut top, &m, k);
                }
                limit_to(&m);
            }
            if clip && let Some(m) = &below {
                limit_to(m);
            }
            if adjusts && let Some(m) = &seen {
                limit_to(m);
            }
            let style = l["style"]
                .as_object()
                .filter(|s| s.values().any(|v| v["off"] != true));
            let shape = style.map(|_| Shape {
                w: width as usize,
                h: height as usize,
                v: cover.as_ref().map_or_else(|| vec![1.; n], |c| c.to_vec()),
            });
            let before = (seen.is_some() && shape.is_some()).then(|| img.clone());
            if let Some(shape) = &shape {
                fx::under(img, shape, &l["style"], opacity);
            }
            let only = BlendIf::new(&l["blendIf"]);
            let fill_opacity = number(l, "fillOpacity", 0., 100., 100.) as f32 / 100.;
            composite(
                img,
                &top,
                mode,
                opacity * fill_opacity,
                cover.as_ref().map(|c| c.as_slice()),
                only.as_ref(),
            );
            if let Some(shape) = &shape {
                fx::over(img, shape, &l["style"], opacity);
            }
            if let Some(seen) = seen.as_deref_mut().filter(|_| !adjusts) {
                let changed = before.as_ref().map(|b| b.as_raw());
                let now = img.as_raw();
                seen.par_iter_mut().enumerate().for_each(|(j, s)| {
                    let mut k =
                        opacity * fill_opacity.max(0.) * cover.as_ref().map_or(1., |c| c[j]);
                    if let Some(old) = changed {
                        // Shadows and lines reach beyond the layer.
                        let d = (0..3)
                            .map(|c| (now[3 * j + c] - old[3 * j + c]).abs())
                            .fold(0., f32::max);
                        k = k.max((d / FULL * 4.).min(1.) * opacity);
                    }
                    *s = 1. - (1. - *s) * (1. - k);
                });
            }
            let next_clipped = list
                .get(at + 1)
                .is_some_and(|&j| flag(&self.all[j], "clip"));
            if !clip && next_clipped {
                below = Some(cover.unwrap_or_else(|| Arc::new(vec![1.; n])));
            }
        }
        Ok(())
    }
}

/// Composite every visible layer over `img`, bottom first. An image layer
/// whose photo is missing from `sources` is skipped.
pub(crate) fn apply(
    img: &mut Work,
    settings: &Value,
    inspect: i32,
    sources: &Sources,
) -> Result<()> {
    if is_noop(settings, inspect) {
        return Ok(());
    }
    let all = layers(settings);
    let view = (VIEW..VIEW + all.len() as i32)
        .contains(&inspect)
        .then(|| (inspect - VIEW) as usize);
    let base = img.clone();
    let saved = settings["selections"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let stack = Stack {
        all,
        base: &base,
        print: fingerprint(&base),
        sources,
        view,
        saved,
    };
    stack.run(img, None, None, 0)?;
    if let Some(i) = view {
        // A piece of the photo itself is chosen by its cut-out.
        let own = &all[i]["image"];
        let mask = if own["asset"] == OWN && own["cut"].is_object() {
            layer_mask(&base, stack.print, &own["cut"], saved)?
        } else {
            stack.mask(i)?
        };
        img.as_mut()
            .par_chunks_exact_mut(3)
            .enumerate()
            .for_each(|(j, p)| {
                let a = 0.55 * mask.as_ref().map_or(1., |m| m[j]);
                for (c, red) in [FULL, 7500., 7500.].into_iter().enumerate() {
                    p[c] = limit(p[c] * (1. - a) + red * a);
                }
            });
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
            json!([{"kind":"nope"}]),
            json!([{"kind":"paint","paint":{"strokes":[{"tool":"nope"}]}}]),
            json!([{"kind":"text","shape":{"type":"rect"}}]),
            json!([{"kind":"adjust","blend":"melt"}]),
            json!([{"kind":"adjust","blend":"pass"}]),
            json!([{"kind":"adjust","adjust":{"exposure":9}}]),
            json!([{"kind":"fill","fill":{"color":"red"}}]),
            json!([{"kind":"adjust","mask":{"parts":[{"kind":"nope"}]}}]),
            json!([{"kind":"adjust","extra":1}]),
        ] {
            assert!(validate_layers(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_channel_selects_by_its_value() {
        let img = frame(4, 4, |_, _| [0.2, 0.4, 0.8]);
        for (name, want) in [
            ("luma", 0.4),
            ("red", 0.2),
            ("blue", 0.8),
            ("hue", 220. / 360.),
            ("saturation", 0.6),
            ("value", 0.8),
        ] {
            let v = channel(&img, &json!({"kind": "channel", "channel": name}))[0];
            assert!((v - want).abs() < 0.03, "{name}: {v}");
        }
    }

    /// The view of a mask is seen wherever the layer stands.
    #[test]
    fn a_mask_inside_a_group_can_be_viewed() {
        for blend in ["pass", "multiply"] {
            let mut img = frame(20, 10, |_, _| [0.4; 3]);
            let s = json!({"layers":[
                {"id":"g","kind":"group","blend":blend,"hidden":blend == "pass"},
                {"kind":"fill","parent":"g","fill":{"color":"#0000ff"},
                    "mask":{"parts":[{"kind":"rect","box":[0,0,0.5,1],"feather":0}]}},
                {"kind":"fill","opacity":1,"fill":{"color":"#00ff00"}}]});
            apply(&mut img, &s, VIEW + 1, &Sources::new()).unwrap();
            let left = img.get_pixel(2, 5).0.map(|v| v / FULL);
            let right = img.get_pixel(17, 5).0.map(|v| v / FULL);
            assert!(left[0] > 0.65 && left[2] < 0.3, "{blend} {left:?}");
            assert!((right[0] - 0.4).abs() < 0.02, "{blend} {right:?}");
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
        let a = layer_mask(&img, 1, &m, &[]).unwrap().unwrap();
        assert!(a[20 * 10 + 2] < 0.01 && a[20 * 10 + 17] > 0.99);
        let m = json!({"parts":[{"kind":"rect","box":[0,0,0.5,1],"feather":0},
            {"kind":"rect","op":"intersect","box":[0,0,1,0.5],"feather":0}]});
        let a = layer_mask(&img, 1, &m, &[]).unwrap().unwrap();
        assert!(a[20 * 2 + 2] > 0.99 && a[20 * 17 + 2] < 0.01 && a[20 * 2 + 17] < 0.01);
    }

    #[test]
    fn blend_modes() {
        let a = [0.5, 0.2, 0.8];
        let b = [0.4, 0.6, 0.1];
        assert_eq!(blend_px(Blend::Normal, a, b), b);
        let near = |mode, want: f32| {
            let got = blend_px(mode, a, b)[0];
            assert!((got - want).abs() < 1e-6, "{mode:?} {got}");
        };
        near(Blend::Multiply, 0.2);
        near(Blend::Screen, 0.7);
        near(Blend::ColorDodge, 0.5 / 0.6);
        near(Blend::LinearBurn, 0.);
        near(Blend::LinearLight, 0.3);
        near(Blend::Exclusion, 0.5);
        near(Blend::Subtract, 0.1);
        let mut kinds = vec![];
        for name in fx::blends() {
            let mode = Blend::named(name);
            assert!(!kinds.contains(&mode), "{name} is not known");
            kinds.push(mode);
            for a in [a, [0., 1., 0.5]] {
                for b in [b, [1., 0., 0.5]] {
                    let r = blend_px(mode, a, b);
                    assert!(
                        r.iter().all(|v| (-1e-4..=1.0001).contains(v)),
                        "{mode:?} {r:?}"
                    );
                }
            }
        }
        let l = blend_px(Blend::Luminosity, a, b);
        assert!((lum(l) - lum(b)).abs() < 1e-4);
    }

    fn run(img: &mut Work, layers: Value) {
        validate_layers(&layers).unwrap();
        apply(img, &json!({ "layers": layers }), -1, &Sources::new()).unwrap();
    }
    fn at(img: &Work, x: u32, y: u32) -> [f32; 3] {
        img.get_pixel(x, y).0.map(|v| v / FULL)
    }

    #[test]
    fn effect_layers_work_like_other_layers() {
        let mut img = frame(20, 10, |_, _| [0.2, 0.4, 0.6]);
        run(
            &mut img,
            json!([{"kind":"effect","effect":{"type":"invert"},"opacity":50,
            "mask":{"parts":[{"kind":"rect","box":[0,0,0.5,1],"feather":0}]}}]),
        );
        assert!((at(&img, 2, 5)[0] - 0.5).abs() < 1e-3);
        assert!((at(&img, 17, 5)[0] - 0.2).abs() < 1e-3);
    }

    #[test]
    fn clipped_layers_stay_on_the_layer_below() {
        let half = json!({"parts":[{"kind":"rect","box":[0,0,0.5,1],"feather":0}]});
        let mut img = frame(20, 10, |_, _| [0.2; 3]);
        run(
            &mut img,
            json!([{"kind":"fill","fill":{"color":"#ff0000"},"mask":half},
            {"kind":"fill","fill":{"color":"#0000ff"},"clip":true}]),
        );
        assert!(at(&img, 2, 5)[2] > 0.99 && (at(&img, 17, 5)[2] - 0.2).abs() < 1e-3);
        // Without the layer below, the clipped one is gone too.
        let mut img = frame(20, 10, |_, _| [0.2; 3]);
        run(
            &mut img,
            json!([{"kind":"fill","fill":{"color":"#ff0000"},"hidden":true},
            {"kind":"fill","fill":{"color":"#0000ff"},"clip":true}]),
        );
        assert!((at(&img, 2, 5)[2] - 0.2).abs() < 1e-3);
    }

    #[test]
    fn groups_mix_as_a_whole() {
        let half = json!({"parts":[{"kind":"rect","box":[0,0,0.5,1],"feather":0}]});
        let list = |blend: &str| {
            json!([{"kind":"fill","fill":{"color":"#808080"},"mask":half,"parent":"g"},
                {"kind":"effect","effect":{"type":"invert"},"parent":"g"},
                {"kind":"group","id":"g","opacity":50,"blend":blend}])
        };
        // Passing through, the inversion also reaches the photo itself.
        let mut img = frame(20, 10, |_, _| [0.2; 3]);
        run(&mut img, list("pass"));
        assert!(
            (at(&img, 17, 5)[0] - 0.5).abs() < 1e-3,
            "{:?}",
            at(&img, 17, 5)
        );
        // On its own, the group only changes what it has drawn.
        let mut img = frame(20, 10, |_, _| [0.2; 3]);
        run(&mut img, list("normal"));
        assert!((at(&img, 17, 5)[0] - 0.2).abs() < 1e-3);
        assert!(
            (at(&img, 2, 5)[0] - 0.35).abs() < 0.01,
            "{:?}",
            at(&img, 2, 5)
        );
        // Hiding the group hides its layers, and a missing group sets them free.
        let mut img = frame(20, 10, |_, _| [0.2; 3]);
        let mut hidden = list("normal");
        hidden[2]["hidden"] = json!(true);
        run(&mut img, hidden);
        assert!((at(&img, 2, 5)[0] - 0.2).abs() < 1e-3);
        let mut img = frame(20, 10, |_, _| [0.2; 3]);
        run(
            &mut img,
            json!([{"kind":"fill","fill":{"color":"#ffffff"},"parent":"gone"}]),
        );
        assert!(at(&img, 2, 5)[0] > 0.99);
        // Groups that contain each other do not hang.
        let mut img = frame(4, 4, |_, _| [0.2; 3]);
        run(
            &mut img,
            json!([{"kind":"group","id":"a","parent":"b"},{"kind":"group","id":"b","parent":"a"},
            {"kind":"fill","fill":{"color":"#ffffff"}}]),
        );
        assert!(at(&img, 2, 2)[0] > 0.99);
    }

    #[test]
    fn blend_if_and_fill_opacity() {
        let mut img = frame(20, 10, |x, _| if x < 10 { [0.1; 3] } else { [0.8; 3] });
        run(
            &mut img,
            json!([{"kind":"fill","fill":{"color":"#ff0000"},"blendIf":{"underLow":128,"soft":10}}]),
        );
        assert!((at(&img, 2, 5)[0] - 0.1).abs() < 1e-3 && at(&img, 17, 5)[0] > 0.99);
        let mut img = frame(40, 40, |_, _| [0.5; 3]);
        run(
            &mut img,
            json!([{"kind":"fill","fill":{"color":"#ff0000"},"fillOpacity":0,
            "mask":{"parts":[{"kind":"rect","box":[0.25,0.25,0.75,0.75],"feather":0}]},
            "style":{"stroke":{"size":100,"color":"#00ff00"},"shadow":{"off":true}}}]),
        );
        // Only the line around the layer is drawn: 100/2000 of 40 pixels.
        assert_eq!(at(&img, 20, 20), [0.5; 3]);
        assert!(at(&img, 9, 20)[1] > 0.9, "{:?}", at(&img, 9, 20));
        assert!((at(&img, 2, 20)[1] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn styles_follow_the_outline() {
        let square = json!({"parts":[{"kind":"rect","box":[0.3,0.3,0.7,0.7],"feather":0}]});
        for id in [
            "shadow",
            "innerShadow",
            "outerGlow",
            "innerGlow",
            "bevel",
            "satin",
            "colorOverlay",
            "gradientOverlay",
            "patternOverlay",
            "stroke",
        ] {
            let mut img = frame(200, 200, |_, _| [0.5; 3]);
            let mut style = json!({});
            style[id] = json!({"size": 100});
            if matches!(id, "colorOverlay" | "gradientOverlay" | "patternOverlay") {
                style[id] = json!({});
            }
            run(
                &mut img,
                json!([{"kind":"fill","fill":{"color":"#808080"},"mask":square,"style":style}]),
            );
            let change = |x0: u32, x1: u32| {
                (x0..x1)
                    .flat_map(|x| (95..105).map(move |y| (x, y)))
                    .flat_map(|(x, y)| at(&img, x, y))
                    .map(|v| (v - 0.5).abs())
                    .fold(0., f32::max)
            };
            let (outside, inside) = (change(45, 58), change(62, 138));
            let outer = matches!(id, "shadow" | "outerGlow" | "stroke");
            assert_eq!(outside > 0.02, outer, "{id} outside {outside}");
            assert_eq!(inside > 0.02, !outer, "{id} inside {inside}");
            assert!(
                img.as_raw().iter().all(|v| (0. ..=FULL).contains(v)),
                "{id}"
            );
        }
    }

    #[test]
    fn fill_and_opacity() {
        let mut img = frame(10, 10, |_, _| [0.; 3]);
        let s = json!({"layers":[{"kind":"fill","opacity":50,"fill":{"color":"#ffffff"}}]});
        apply(&mut img, &s, -1, &Sources::new()).unwrap();
        assert!((img.get_pixel(3, 3).0[1] / FULL - 0.5).abs() < 1e-3);
        let g = draw::flood(
            10,
            1,
            &json!({"color":"#000000","color2":"#ffffff","angle":0}),
        );
        // The ramp that fills have had since they were added.
        for (x, c) in g.px.iter().enumerate() {
            assert!((c[0] - (x as f32 + 0.5) / 10.).abs() < 1e-4, "{x}: {c:?}");
        }
    }

    #[test]
    fn drawn_layers_change_what_they_cover() {
        let photo = || frame(120, 90, |x, y| [x as f32 / 160., y as f32 / 120., 0.3]);
        for l in [
            json!({"kind": "text", "text": {"text": "あA", "size": 40, "x": 0.5, "y": 0.5,
                "align": "center", "fill": {"color": "#ffffff"}}}),
            json!({"kind": "shape", "shape": {"type": "ellipse", "x": 0.5, "y": 0.5,
                "w": 0.5, "h": 0.5, "fill": {"color": "#ff0000"}}}),
            json!({"kind": "paint", "paint": {"strokes": [
                {"tool": "brush", "p": [[0.4, 0.5], [0.6, 0.5]], "size": 0.3, "color": "#00ff00"}]}}),
            json!({"kind": "reshape", "reshape": {"type": "liquify", "strokes": [
                {"tool": "bloat", "p": [[0.5, 0.5], [0.52, 0.5]], "size": 0.6, "strength": 100}]}}),
            json!({"kind": "fill", "fill": {"type": "radial", "color": "#ffffff",
                "color2": "#000000", "clear": 100, "scale": 60}}),
        ] {
            let s = json!({ "layers": [l] });
            validate_layers(&s["layers"]).unwrap();
            let mut img = photo();
            apply(&mut img, &s, -1, &Sources::new()).unwrap();
            let before = photo();
            let differs = |x, y| {
                (0..3)
                    .any(|c| (img.get_pixel(x, y).0[c] - before.get_pixel(x, y).0[c]).abs() > 300.)
            };
            let n = (0..120 * 90).filter(|i| differs(i % 120, i / 120)).count();
            assert!(n > 60, "{l}: {n}");
            assert!(!differs(2, 2) && !differs(117, 87), "{l}");
        }
        for (kind, extra) in [
            (
                "text",
                json!({"text": {"text": "■", "size": 60, "x": 0.5, "y": 0.5}}),
            ),
            (
                "path",
                json!({"shape": {"type": "rect", "x": 0.5, "y": 0.5, "w": 0.4, "h": 0.4}}),
            ),
            ("channel", json!({"channel": "red", "low": 60, "high": 120})),
            ("saved", json!({"id": "s1"})),
        ] {
            let mut part = extra.clone();
            part["kind"] = json!(kind);
            let s = json!({
                "layers": [{"kind": "fill", "fill": {"color": "#ffffff"},
                    "mask": {"parts": [part], "clean": 50}}],
                "selections": [{"id": "s1", "name": "右", "mask": {"parts": [
                    {"kind": "rect", "x0": 0.4, "y0": 0.3, "x1": 0.8, "y1": 0.8, "box": [0.4, 0.3, 0.8, 0.8]}]}}],
            });
            validate_layers(&s["layers"]).unwrap();
            validate_saved(&s["selections"]).unwrap();
            let mut img = photo();
            apply(&mut img, &s, -1, &Sources::new()).unwrap();
            let white = img
                .pixels()
                .filter(|p| p.0.iter().all(|v| *v > 0.9 * FULL))
                .count();
            assert!((100..9000).contains(&white), "{kind}: {white}");
        }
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
        // A piece of the photo itself, moved to the right.
        let mut img = frame(40, 20, |x, _| [f32::from(u8::from(x < 10)); 3]);
        let s = json!({"layers":[{"kind":"image","image":{"asset":"@base","x":0.5,
            "cut":{"parts":[{"kind":"rect","box":[0, 0, 0.25, 1]}]}}}]});
        validate_layers(&s["layers"]).unwrap();
        assert!(image_assets(&s).is_empty());
        apply(&mut img, &s, -1, &sources).unwrap();
        let row: Vec<bool> = (0..40)
            .map(|x| img.get_pixel(x, 9).0[0] > 0.5 * FULL)
            .collect();
        assert!(row[4] && !row[14] && row[24] && !row[34], "{row:?}");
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
