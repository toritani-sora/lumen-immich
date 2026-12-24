//! Post-development effects, computed at the preview or export resolution.
//!
//! The developed 16-bit frame is converted once to 32-bit floats. Curves,
//! depth blur, glow, local adjustments and color nodes then exchange floats,
//! so successive edits no longer round to 16 bits between stages. Each stage
//! keeps the same 0 to 65535 range limits as before, so existing edits keep
//! their look and only the intermediate rounding disappears.
use crate::{
    Rgb16Image,
    blur::Field,
    brush, geometry,
    settings::{flag, number},
};
use anyhow::{Context, Result, bail, ensure};
use rayon::prelude::*;
use serde_json::Value;

fn percent(v: &Value, key: &str, default: f64) -> f32 {
    (number(v, key, 0., 100., default) * 0.01) as f32
}
fn luma(c: &[f32; 3]) -> f32 {
    c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114
}
/// Working pixels in 16-bit units (0 to 65535) without rounding.
pub(crate) type Work = image::ImageBuffer<image::Rgb<f32>, Vec<f32>>;
pub(crate) const FULL: f32 = 65535.;

fn color(img: &Work, i: usize) -> [f32; 3] {
    let p = &img.as_raw()[3 * i..3 * i + 3];
    [p[0], p[1], p[2]]
}
/// The 16-bit range, mapping NaN to black exactly like the former `as u16`.
#[inline]
#[allow(clippy::manual_clamp)]
pub(crate) fn limit(v: f32) -> f32 {
    v.max(0.).min(FULL)
}
fn widen(img: &Rgb16Image) -> Work {
    let data = img.as_raw().par_iter().map(|&v| f32::from(v)).collect();
    Work::from_raw(img.width(), img.height(), data).expect("same dimensions")
}
/// Only the AI models still consume 16-bit pixels. Their output is a mask,
/// never image data, so this rounding does not reach the photo.
fn narrow(img: &Work) -> Rgb16Image {
    let data = img
        .as_raw()
        .par_iter()
        .map(|&v| limit(v).round() as u16)
        .collect();
    Rgb16Image::from_raw(img.width(), img.height(), data).expect("same dimensions")
}

/// Build a 65,536-entry float table once per channel. The pixel loop
/// interpolates between entries, so fractional inputs stay fractional.
fn curve_lut(points: &[Value]) -> Result<Vec<f32>> {
    use crate::tone_curve::{MAX_KNOTS, fit};
    let mut storage = [[0.0; 3]; MAX_KNOTS];
    let points = &points[..points.len().min(MAX_KNOTS)];
    for (knot, point) in storage.iter_mut().zip(points) {
        for i in 0..2 {
            knot[i] = point[i].as_f64().context("カーブの制御点が無効です。")?;
        }
    }
    let knots = fit(&mut storage[..points.len()]);
    let first = knots.first().context("カーブの制御点がありません。")?;
    let mut lut = Vec::with_capacity(65536);
    let quantize = |y: f64| (y.clamp(0.0, 1.0) * 65535.0) as f32;
    let level = |x: f64| (x * 65535.0).ceil() as usize;
    lut.resize(level(first[0]), quantize(first[1]));
    for pair in knots.windows(2) {
        let [x0, y0, m0] = pair[0];
        let [x1, y1, m1] = pair[1];
        let h = x1 - x0;
        let dy = y1 - y0;
        let (a, b) = (h * m0, h * m1);
        let c = 3.0 * dy - 2.0 * a - b;
        let d = a + b - 2.0 * dy;
        for i in lut.len()..level(x1) {
            let t = ((i as f64 / 65535.0 - x0) / h).clamp(0.0, 1.0);
            let y = if knots.len() == 2 {
                y0 + dy * t
            } else {
                y0 + t * (a + t * (c + t * d))
            };
            lut.push(quantize(y));
        }
    }
    lut.resize(65536, quantize(knots[knots.len() - 1][1]));
    Ok(lut)
}

#[inline]
fn lookup(lut: &[f32], x: f32) -> f32 {
    let x = limit(x);
    let i = (x as usize).min(65534);
    let t = x - i as f32;
    lut[i] + (lut[i + 1] - lut[i]) * t
}

/// The points of a curve that changes something: not empty, and not the
/// straight line from black to white that the curve editor starts from.
pub fn active_curve(points: &Value) -> Option<&Vec<Value>> {
    let points = points.as_array().filter(|p| !p.is_empty())?;
    let at = |p: &Value| Some((p.get(0)?.as_f64()?, p.get(1)?.as_f64()?));
    let straight =
        points.len() == 2 && at(&points[0]) == Some((0., 0.)) && at(&points[1]) == Some((1., 1.));
    (!straight).then_some(points)
}

pub(crate) fn curves(img: &mut Work, settings: &Value) -> Result<()> {
    for (channel, key) in ["curve", "redCurve", "greenCurve", "blueCurve"]
        .into_iter()
        .enumerate()
    {
        let Some(points) = active_curve(&settings[key]) else {
            continue;
        };
        let lut = curve_lut(points)?;
        img.as_mut().par_chunks_exact_mut(3).for_each(|p| {
            if channel == 0 {
                for c in p {
                    *c = lookup(&lut, *c);
                }
            } else {
                p[channel - 1] = lookup(&lut, p[channel - 1]);
            }
        });
    }
    Ok(())
}

fn ai(img: &Work, kind: &str) -> Result<Vec<f32>> {
    let data = lumen_ai::mask(&narrow(img), kind)?;
    ensure!(
        data.len() == img.as_raw().len() / 3,
        "AI マスクのサイズが無効です。"
    );
    Ok(data)
}

fn depth_blur(img: &mut Work, s: &Value) -> Result<()> {
    let amount = percent(s, "blur", 0.);
    if amount <= 0. {
        return Ok(());
    }
    let focus = percent(s, "focus", 65.);
    let depth = ai(img, "depth")?;
    let (w, h) = (img.width() as usize, img.height() as usize);
    let blurred = Field::new(w, h, w.max(h) as f32 * amount * 0.015, |i| color(img, i));
    img.as_mut()
        .par_chunks_exact_mut(3)
        .enumerate()
        .for_each(|(i, p)| {
            let amount = ((f32::abs(depth[i] - focus) - 0.08) * 3.).clamp(0., 1.);
            if amount == 0. {
                return;
            }
            let b = blurred.sample(i);
            for c in 0..3 {
                p[c] = limit(p[c] * (1. - amount) + b[c] * amount);
            }
        });
    Ok(())
}

pub(crate) struct Glow {
    halo: Field<3>,
    amount: f32,
    diffuse: bool,
}
impl Glow {
    pub(crate) fn new(img: &Work, s: &Value) -> Option<Self> {
        let amount = percent(s, "glow", 0.);
        if amount == 0. {
            return None;
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let radius = w.max(h) as f32 * number(s, "radius", 1., 100., 35.) as f32 * 0.00042;
        let diffuse = s["glowStyle"] == "diffuse";
        let halation = s["glowStyle"] == "halation";
        let halo = Field::new(w, h, radius, |i| {
            let mut x = color(img, i);
            if !diffuse {
                let a = ((luma(&x) / 65535. - 0.45) * 2.).clamp(0., 1.);
                for c in &mut x {
                    *c *= a;
                }
            }
            if halation {
                x[0] *= 1.2;
                x[1] *= 0.36;
                x[2] *= 0.08;
            }
            x
        });
        Some(Self {
            halo,
            amount,
            diffuse,
        })
    }
    pub(crate) fn blend(&self, i: usize, x: &mut [f32; 3]) {
        let halo = self.halo.sample(i);
        for c in 0..3 {
            x[c] = if self.diffuse {
                x[c] + (halo[c] - x[c]) * 0.55 * self.amount
            } else {
                (x[c] + (1. - x[c] / 65535.) * halo[c] * self.amount).min(65535.)
            };
        }
    }
}

pub(crate) fn mask_map(img: &Work, m: &Value) -> Result<Vec<f32>> {
    let kind = m["kind"].as_str().unwrap_or_default();
    let (w, h) = (img.width() as usize, img.height() as usize);
    let cx = number(m, "x", 0., 1., 0.5) as f32;
    let cy = number(m, "y", 0., 1., 0.5) as f32;
    let r = number(m, "r", 0.001, 2., 0.28) as f32;
    let feather = percent(m, "feather", 50.).max(0.01);
    let center = percent(m, "center", 55.);
    let (sn, cs) = (number(m, "angle", -180., 180., 0.) as f32)
        .to_radians()
        .sin_cos();
    let ramp = |d: f32| ((r - d) / (feather * r)).clamp(0., 1.);
    let mut alpha = match kind {
        "subject" | "background" => ai(img, "subject")?,
        "sky" | "vegetation" | "water" | "mountains" | "buildings" | "people" | "roads"
        | "ground" | "animals" | "vehicles" => {
            let mut map = ai(img, kind)?;
            // The scene selector has already fitted the default edge to the
            // underlying photo. Feather values above 50 soften it further.
            let sigma = (feather - 0.5) * w.max(h) as f32 * 0.01;
            if sigma > 0.4 {
                let soft = Field::new(w, h, sigma, |i| [map[i]]);
                map.par_iter_mut()
                    .enumerate()
                    .for_each(|(i, a)| *a = soft.sample(i)[0]);
            } else if feather < 0.5 {
                map.par_iter_mut()
                    .for_each(|a| *a = ((*a - 0.5) / (2. * feather) + 0.5).clamp(0., 1.));
            }
            map
        }
        "depth" => {
            let mut depth = ai(img, "depth")?;
            depth
                .par_iter_mut()
                .for_each(|x| *x = ramp((*x - center).abs()));
            depth
        }
        "luma" => (0..w * h)
            .into_par_iter()
            .map(|i| ramp((luma(&color(img, i)) / 65535. - center).abs()))
            .collect(),
        "linear" | "radial" => (0..w * h)
            .into_par_iter()
            .map(|i| {
                let x = (i % w) as f32 / w as f32 - cx;
                let y = (i / w) as f32 / h as f32 - cy;
                if kind == "radial" {
                    ramp((x * w as f32).hypot(y * h as f32) / w.min(h) as f32)
                } else {
                    (0.5 - (x * sn + y * cs) / (r * 2.)).clamp(0., 1.)
                }
            })
            .collect(),
        "brush" => {
            let painted = brush::paint(w, h, &m["strokes"])?;
            if feather <= 0.01 {
                painted.into_iter().map(|x| x as f32 / 255.).collect()
            } else {
                let soft = Field::new(w, h, w.max(h) as f32 * feather * 0.004, |i| {
                    [painted[i] as f32 / 255.]
                });
                (0..w * h)
                    .into_par_iter()
                    .map(|i| soft.sample(i)[0].clamp(0., 1.))
                    .collect()
            }
        }
        "rect" | "lasso" | "ellipse" | "polygon" | "magnetic" => {
            let mut a = match kind {
                "rect" => crate::selection::rect(w, h, m),
                "ellipse" => crate::selection::ellipse(w, h, m),
                "magnetic" => crate::selection::magnetic(img, m),
                _ => crate::selection::lasso(w, h, m),
            };
            crate::selection::soften(w, h, &mut a, m);
            a
        }
        "wand" => crate::selection::wand(img, m)?,
        "color" => crate::selection::color_range(img, m),
        "focus" => crate::selection::in_focus(img, m),
        "quick" => crate::selection::quick(img, m)?,
        "object" => crate::selection::object(img, m, |part| ai(part, "subject"))?,
        _ => bail!("未対応のマスクです。"),
    };
    crate::selection::refine(img, &mut alpha, m);
    if flag(m, "invert") != (kind == "background") {
        alpha.par_iter_mut().for_each(|a| *a = 1. - *a);
    }
    Ok(alpha)
}

fn local(img: &mut Work, mask: &Value, alpha: &[f32], inspect: bool) {
    let gain = (number(mask, "exposure", -5., 5., 0.) as f32 / 2.2).exp2();
    let signed = |key| number(mask, key, -100., 100., 0.) as f32;
    let contrast = 1. + signed("contrast") * 0.0075;
    let sat = 1. + signed("saturation") * 0.01;
    let temp = signed("temp") * 0.003;
    let tint = [1. + temp, 1., 1. - temp];
    let amount = if inspect {
        0.55
    } else {
        percent(mask, "amount", 100.)
    };
    let glow = if inspect { None } else { Glow::new(img, mask) };
    img.as_mut()
        .par_chunks_exact_mut(3)
        .enumerate()
        .for_each(|(i, p)| {
            let a = amount * alpha[i];
            if a <= 0. {
                return;
            }
            let mut x = [65535., 7500., 7500.];
            if !inspect {
                x = [p[0], p[1], p[2]];
                if let Some(g) = &glow {
                    g.blend(i, &mut x);
                }
                for c in &mut x {
                    *c = (*c * gain - 30000.) * contrast + 30000.;
                }
                let y = luma(&x);
                for c in 0..3 {
                    x[c] = (y + (x[c] - y) * sat) * tint[c];
                }
            }
            for c in 0..3 {
                p[c] = limit(p[c] * (1. - a) + a * x[c]);
            }
        });
}

/// Apply geometry, healing, curves, depth blur, glow, local adjustments and color nodes.
/// A nonnegative inspection index substitutes a red selection overlay.
pub fn apply(rgb: Rgb16Image, settings: &Value, inspect: i32) -> Result<Rgb16Image> {
    Ok(apply_with_node_thumbs(rgb, settings, inspect, false)?.0)
}

/// Optionally render a vertical contact sheet from the same pre-graph image.
/// All normal edits run once, regardless of how many nodes are displayed.
pub fn apply_with_node_thumbs(
    rgb: Rgb16Image,
    settings: &Value,
    inspect: i32,
    node_thumbs: bool,
) -> Result<(Rgb16Image, Option<image::RgbImage>)> {
    let (img, sheet) = apply_precise_with_node_thumbs(rgb, settings, inspect, node_thumbs)?;
    Ok((crate::output::quantize16(&img), sheet))
}

/// The same edits as [`apply`], returned as 32-bit floats from 0.0 to 1.0
/// without a final rounding step. Use [`crate::dither8`] for 8-bit output.
pub fn apply_precise(
    rgb: Rgb16Image,
    settings: &Value,
    inspect: i32,
) -> Result<image::Rgb32FImage> {
    Ok(apply_precise_with_node_thumbs(rgb, settings, inspect, false)?.0)
}

/// Masks that change pixels, in the order they are applied.
fn active_masks(settings: &Value, inspect: i32) -> Vec<(usize, &Value)> {
    settings["masks"]
        .as_array()
        .map(|masks| {
            masks
                .iter()
                .take(30)
                .enumerate()
                .filter(|(i, m)| {
                    !flag(m, "hidden")
                        && (*i as i32 == inspect
                            || ["exposure", "contrast", "temp", "saturation", "glow"]
                                .iter()
                                .any(|k| m[*k].as_f64().unwrap_or_default() != 0.))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// True when the effects after development are only turns, flips and a crop,
/// which copy pixels exactly. A live frame can then skip the float stages and
/// show LightCraft's 8-bit output as it is: the result is the same pixels.
pub fn only_geometry(settings: &Value, inspect: i32) -> bool {
    inspect < 0
        && number(settings, "angle", -45., 45., 0.) == 0.
        && !settings["heal"].as_array().is_some_and(|s| !s.is_empty())
        && ["curve", "redCurve", "greenCurve", "blueCurve"]
            .iter()
            .all(|k| active_curve(&settings[*k]).is_none())
        && percent(settings, "blur", 0.) <= 0.
        && percent(settings, "glow", 0.) == 0.
        && active_masks(settings, inspect).is_empty()
        && crate::grading::is_noop(&settings["gradeGraph"])
        && crate::point_color::is_noop(settings, inspect)
        && crate::layers::is_noop(settings, inspect)
        && crate::canvas::is_noop(settings)
}

/// [`apply_precise`] for frames where [`only_geometry`] holds, on 8-bit pixels.
pub fn apply_geometry8(rgb: image::RgbImage, settings: &Value) -> Result<image::RgbImage> {
    geometry::transform_exact(rgb, settings)
}

pub fn apply_precise_with_node_thumbs(
    rgb: Rgb16Image,
    settings: &Value,
    inspect: i32,
    node_thumbs: bool,
) -> Result<(image::Rgb32FImage, Option<image::RgbImage>)> {
    apply_layered(
        rgb,
        settings,
        inspect,
        node_thumbs,
        &crate::layers::Sources::new(),
    )
}

/// The editor's earlier masks, each with its own adjustments.
pub(crate) fn apply_masks(img: &mut Work, settings: &Value, inspect: i32) -> Result<()> {
    let active = active_masks(settings, inspect);
    // Multiple masks must always sample the same pre-adjustment pixels.
    let base = (active.len() > 1).then(|| img.clone());
    for (idx, m) in active {
        let alpha = mask_map(base.as_ref().unwrap_or(img), m)?;
        local(img, m, &alpha, idx as i32 == inspect);
    }
    Ok(())
}

/// [`apply_precise_with_node_thumbs`] with the pixels of the other photos
/// that image layers place ([`crate::image_assets`] names them).
pub fn apply_layered(
    rgb: Rgb16Image,
    settings: &Value,
    inspect: i32,
    node_thumbs: bool,
    sources: &crate::layers::Sources,
) -> Result<(image::Rgb32FImage, Option<image::RgbImage>)> {
    // Rotation, flips and crops copy pixels exactly. Straightening and healing
    // round once to 16 bits here, before any tonal edit is applied.
    let mut img = widen(&brush::repair(
        geometry::transform(rgb, settings)?,
        settings,
    )?);
    curves(&mut img, settings)?;
    crate::point_color::apply(&mut img, settings, inspect);
    depth_blur(&mut img, settings)?;
    if let Some(glow) = Glow::new(&img, settings) {
        img.as_mut()
            .par_chunks_exact_mut(3)
            .enumerate()
            .for_each(|(i, p)| {
                let mut x = [p[0], p[1], p[2]];
                glow.blend(i, &mut x);
                for c in 0..3 {
                    p[c] = limit(x[c]);
                }
            });
    }
    apply_masks(&mut img, settings, inspect)?;
    crate::canvas::repaint(&mut img, settings);
    crate::layers::apply(&mut img, settings, inspect, sources)?;
    let sheet = crate::grading::apply(&mut img, &settings["gradeGraph"], node_thumbs)?;
    let (w, h) = img.dimensions();
    let mut data = img.into_raw();
    data.par_iter_mut().for_each(|v| *v = limit(*v) / FULL);
    let out = image::Rgb32FImage::from_raw(w, h, data).context("画像サイズが無効です。")?;
    Ok((out, sheet))
}
