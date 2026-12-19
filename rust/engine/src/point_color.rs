//! Point color: shift the hue, saturation and luminance of one sampled colour
//! and its neighbours, as in Lightroom's Point Color. Each point keeps the
//! sampled colour (`hue` in degrees, `sat` and `lum` from 0 to 1), how far
//! the selection reaches in each dimension, and the shifts.
//!
//! ```json
//! "pointColors": [{"hue":210,"sat":0.45,"lum":0.5,
//!   "hueRange":30,"satRange":50,"lumRange":50,
//!   "hueShift":0,"satShift":-40,"lumShift":10}]
//! ```
use crate::effects::{FULL, Work, limit};
use anyhow::{Result, ensure};
use rayon::prelude::*;
use serde_json::Value;

pub const MAX_POINTS: usize = 8;
/// Inspection index that shows point `i`'s selection: `VIEW + i`.
pub const VIEW: i32 = 1000;

const FIELDS: [(&str, f64, f64); 9] = [
    ("hue", 0., 360.),
    ("sat", 0., 1.),
    ("lum", 0., 1.),
    ("hueRange", 0., 100.),
    ("satRange", 0., 100.),
    ("lumRange", 0., 100.),
    ("hueShift", -100., 100.),
    ("satShift", -100., 100.),
    ("lumShift", -100., 100.),
];

/// Rejects anything but up to eight points of known numeric fields in range.
pub fn validate_point_colors(v: &Value) -> Result<()> {
    const BAD: &str = "ポイントカラーの設定が無効です。";
    let list = v.as_array();
    ensure!(list.is_some_and(|l| l.len() <= MAX_POINTS), "{BAD}");
    for p in list.into_iter().flatten() {
        let fields = p.as_object();
        ensure!(fields.is_some(), "{BAD}");
        for (k, x) in fields.into_iter().flatten() {
            if k == "hidden" {
                ensure!(x.is_boolean(), "{BAD}");
                continue;
            }
            let Some(&(_, lo, hi)) = FIELDS.iter().find(|f| f.0 == k) else {
                anyhow::bail!("{BAD}");
            };
            ensure!(x.as_f64().is_some_and(|n| (lo..=hi).contains(&n)), "{BAD}");
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
struct Point {
    hue: f32,
    sat: f32,
    lum: f32,
    /// Half widths: full effect inside `inner`, none beyond `outer`.
    hue_inner: f32,
    hue_outer: f32,
    sat_inner: f32,
    sat_outer: f32,
    lum_inner: f32,
    lum_outer: f32,
    dh: f32,
    ds: f32,
    dl: f32,
}

fn num(p: &Value, k: &str, lo: f64, hi: f64, def: f64) -> f32 {
    p[k].as_f64().unwrap_or(def).clamp(lo, hi) as f32
}

impl Point {
    fn parse(p: &Value) -> Self {
        let range = |k: &str, def: f64| num(p, k, 0., 100., def) / 100.;
        // Hue reaches 6 to 90 degrees each side; saturation and luminance
        // 0.04 to 0.7 each side. The outer half is a soft falloff.
        let h = 6. + 84. * range("hueRange", 30.);
        let s = 0.04 + 0.66 * range("satRange", 50.);
        let l = 0.04 + 0.66 * range("lumRange", 50.);
        Point {
            hue: num(p, "hue", 0., 360., 0.),
            sat: num(p, "sat", 0., 1., 0.5),
            lum: num(p, "lum", 0., 1., 0.5),
            hue_inner: h * 0.5,
            hue_outer: h,
            sat_inner: s * 0.5,
            sat_outer: s,
            lum_inner: l * 0.5,
            lum_outer: l,
            dh: num(p, "hueShift", -100., 100., 0.) * 0.3,
            ds: num(p, "satShift", -100., 100., 0.) / 100.,
            dl: num(p, "lumShift", -100., 100., 0.) / 100.,
        }
    }

    fn active(&self) -> bool {
        self.dh != 0. || self.ds != 0. || self.dl != 0.
    }

    /// How much a colour belongs to this point, 0 to 1.
    fn weight(&self, h: f32, s: f32, l: f32) -> f32 {
        let mut dh = (h - self.hue).abs() % 360.;
        if dh > 180. {
            dh = 360. - dh;
        }
        // Hue means little for nearly grey pixels: fade the hue test out
        // below 8 % saturation unless the sample itself was grey.
        let hue_w = falloff(dh, self.hue_inner, self.hue_outer);
        let grey = (s / 0.08).min(1.);
        let hue_w = if self.sat < 0.08 { 1. } else { hue_w * grey };
        hue_w
            * falloff((s - self.sat).abs(), self.sat_inner, self.sat_outer)
            * falloff((l - self.lum).abs(), self.lum_inner, self.lum_outer)
    }

    fn shift(&self, hsl: &mut [f32; 3], w: f32) {
        if w <= 0. {
            return;
        }
        hsl[0] = (hsl[0] + self.dh * w).rem_euclid(360.);
        let ds = self.ds * w;
        hsl[1] = if ds >= 0. {
            hsl[1] + (1. - hsl[1]) * ds
        } else {
            hsl[1] * (1. + ds)
        };
        let dl = self.dl * w * 0.5;
        hsl[2] = if dl >= 0. {
            hsl[2] + (1. - hsl[2]) * dl
        } else {
            hsl[2] * (1. + dl)
        };
    }
}

fn falloff(d: f32, inner: f32, outer: f32) -> f32 {
    if d <= inner {
        1.
    } else if d >= outer {
        0.
    } else {
        let t = (outer - d) / (outer - inner);
        t * t * (3. - 2. * t)
    }
}

pub(crate) fn rgb_to_hsl(r: f32, g: f32, b: f32) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d <= 1e-6 {
        return [0., 0., l];
    }
    let s = if l > 0.5 { d / (2. - max - min) } else { d / (max + min) };
    let h = if max == r {
        (g - b) / d + if g < b { 6. } else { 0. }
    } else if max == g {
        (b - r) / d + 2.
    } else {
        (r - g) / d + 4.
    };
    [h * 60., s.clamp(0., 1.), l]
}

pub(crate) fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    if s <= 0. {
        return [l, l, l];
    }
    let q = if l < 0.5 { l * (1. + s) } else { l + s - l * s };
    let p = 2. * l - q;
    let h = h / 360.;
    let f = |mut t: f32| {
        t = t.rem_euclid(1.);
        if t < 1. / 6. {
            p + (q - p) * 6. * t
        } else if t < 0.5 {
            q
        } else if t < 2. / 3. {
            p + (q - p) * (2. / 3. - t) * 6.
        } else {
            p
        }
    };
    [f(h + 1. / 3.), f(h), f(h - 1. / 3.)]
}

fn points(settings: &Value) -> Vec<(usize, Point)> {
    settings["pointColors"]
        .as_array()
        .map(|l| {
            l.iter()
                .take(MAX_POINTS)
                .enumerate()
                .filter(|(_, p)| p["hidden"] != true)
                .map(|(i, p)| (i, Point::parse(p)))
                .collect()
        })
        .unwrap_or_default()
}

/// True when point colour changes no pixels.
pub fn is_noop(settings: &Value, inspect: i32) -> bool {
    !(VIEW..VIEW + MAX_POINTS as i32).contains(&inspect) && points(settings).iter().all(|(_, p)| !p.active())
}

/// Applies every visible point. With `inspect` = [`VIEW`] + i, shows point
/// i's selection instead: its colours kept, everything else grey.
pub(crate) fn apply(img: &mut Work, settings: &Value, inspect: i32) {
    let all = points(settings);
    let view = (VIEW..VIEW + MAX_POINTS as i32)
        .contains(&inspect)
        .then(|| (inspect - VIEW) as usize);
    let view = view.and_then(|v| all.iter().find(|(i, _)| *i == v).map(|(_, p)| *p));
    let active: Vec<Point> = all.into_iter().map(|(_, p)| p).filter(Point::active).collect();
    if view.is_none() && active.is_empty() {
        return;
    }
    img.as_mut().par_chunks_exact_mut(3).for_each(|px| {
        let (r, g, b) = (px[0] / FULL, px[1] / FULL, px[2] / FULL);
        let hsl = rgb_to_hsl(r.clamp(0., 1.), g.clamp(0., 1.), b.clamp(0., 1.));
        if let Some(p) = view {
            let w = p.weight(hsl[0], hsl[1], hsl[2]);
            let y = (r * 0.299 + g * 0.587 + b * 0.114) * FULL;
            for c in 0..3 {
                px[c] = limit(y + (px[c] - y) * w);
            }
            return;
        }
        // Every point selects from the original colour, so the order of
        // points does not change which pixels they reach.
        let weights: Vec<f32> = active.iter().map(|p| p.weight(hsl[0], hsl[1], hsl[2])).collect();
        if weights.iter().all(|w| *w <= 0.) {
            return;
        }
        let mut out = hsl;
        for (p, w) in active.iter().zip(&weights) {
            p.shift(&mut out, *w);
        }
        let rgb = hsl_to_rgb(out[0], out[1].clamp(0., 1.), out[2].clamp(0., 1.));
        for c in 0..3 {
            px[c] = limit(rgb[c] * FULL);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn one(r: f32, g: f32, b: f32, settings: &Value, inspect: i32) -> [f32; 3] {
        let mut img = Work::from_raw(1, 1, vec![r * FULL, g * FULL, b * FULL]).unwrap();
        apply(&mut img, settings, inspect);
        let p = img.as_raw();
        [p[0] / FULL, p[1] / FULL, p[2] / FULL]
    }

    #[test]
    fn hsl_round_trip() {
        for c in [[0.2, 0.5, 0.9], [1., 0., 0.], [0.3, 0.3, 0.3], [0.9, 0.8, 0.1]] {
            let h = rgb_to_hsl(c[0], c[1], c[2]);
            let back = hsl_to_rgb(h[0], h[1], h[2]);
            for i in 0..3 {
                assert!((back[i] - c[i]).abs() < 1e-4, "{c:?} {back:?}");
            }
        }
    }

    #[test]
    fn shifts_only_the_sampled_colour() {
        let blue = rgb_to_hsl(0.2, 0.4, 0.9);
        let s = json!({"pointColors":[{"hue":blue[0],"sat":blue[1],"lum":blue[2],"satShift":-100}]});
        // The sampled blue loses its saturation.
        let out = one(0.2, 0.4, 0.9, &s, -1);
        let hsl = rgb_to_hsl(out[0], out[1], out[2]);
        assert!(hsl[1] < 0.01, "{hsl:?}");
        // A red is untouched.
        let red = one(0.9, 0.2, 0.2, &s, -1);
        assert!((red[0] - 0.9).abs() < 1e-4 && (red[1] - 0.2).abs() < 1e-4);
        assert!(!is_noop(&s, -1));
        assert!(is_noop(&json!({"pointColors":[{"hue":10}]}), -1));
    }

    #[test]
    fn hue_shift_moves_hue() {
        let green = rgb_to_hsl(0.2, 0.8, 0.2);
        let s = json!({"pointColors":[{"hue":green[0],"sat":green[1],"lum":green[2],"hueShift":100}]});
        let out = one(0.2, 0.8, 0.2, &s, -1);
        let h = rgb_to_hsl(out[0], out[1], out[2])[0];
        assert!((h - (green[0] + 30.)).abs() < 0.5, "{h}");
    }

    #[test]
    fn view_greys_out_other_colours() {
        let blue = rgb_to_hsl(0.2, 0.4, 0.9);
        let s = json!({"pointColors":[{"hue":blue[0],"sat":blue[1],"lum":blue[2]}]});
        let red = one(0.9, 0.2, 0.2, &s, VIEW);
        assert!((red[0] - red[1]).abs() < 1e-4 && (red[1] - red[2]).abs() < 1e-4);
        let kept = one(0.2, 0.4, 0.9, &s, VIEW);
        assert!((kept[2] - 0.9).abs() < 1e-3);
    }

    #[test]
    fn validation() {
        assert!(validate_point_colors(&json!([{"hue":10,"satShift":-20,"hidden":true}])).is_ok());
        assert!(validate_point_colors(&json!([{"hue":400}])).is_err());
        assert!(validate_point_colors(&json!([{"other":1}])).is_err());
        assert!(validate_point_colors(&json!(vec![json!({}); 9])).is_err());
        assert!(validate_point_colors(&json!({})).is_err());
    }
}
