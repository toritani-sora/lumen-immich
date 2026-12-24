//! Styles drawn from the outline of a layer: shadows, glows, bevel, strokes.
use super::{P, SPEC, tools::*};
use crate::{
    effects::{FULL, Work, limit},
    layers::{Blend, blend_px},
};
use rayon::prelude::*;
use serde_json::Value;

/// How much of each pixel the layer covers, 0..1.
pub(crate) type Shape = Map;

fn part<'a>(style: &'a Value, id: &str) -> Option<P<'a>> {
    let v = &style[id];
    if !v.is_object() || v["off"] == true {
        return None;
    }
    Some(P {
        params: SPEC.styles.get(id)?,
        v,
    })
}

/// Lay a colour over the picture; `ink` gives colour and strength per pixel.
fn lay(img: &mut Work, mode: Blend, ink: impl Fn(usize) -> (Px, f32) + Sync) {
    img.as_mut()
        .par_chunks_exact_mut(3)
        .enumerate()
        .for_each(|(i, p)| {
            let (color, k) = ink(i);
            if k <= 0. {
                return;
            }
            let a = [p[0], p[1], p[2]].map(|v| (v / FULL).clamp(0., 1.));
            let b = blend_px(mode, a, color);
            for c in 0..3 {
                p[c] = limit((a[c] + (b[c] - a[c]) * k.min(1.)) * FULL);
            }
        });
}
/// The outline moved away from a light at `angle`, softened and widened.
fn cast(shape: &Shape, angle: f32, distance: f32, size: f32, spread: f32) -> Map {
    let (dx, dy) = direction(angle);
    let grow = size * spread;
    let wide = if grow >= 1. {
        let src: Vec<[f32; 1]> = shape.v.iter().map(|v| [*v]).collect();
        let v = spread_max(shape.w, shape.h, &src, grow, true, false)
            .into_iter()
            .map(|v| v[0])
            .collect();
        Map {
            w: shape.w,
            h: shape.h,
            v,
        }
    } else {
        shape.clone()
    };
    let soft = wide.blur((size - grow).max(0.) * 0.5);
    if distance < 0.05 {
        return soft;
    }
    // The picture ends at its border, but the outline does not come back in.
    soft.make(|x, y| {
        let (u, v) = (x + dx * distance, y + dy * distance);
        if u < 0. || v < 0. || u > shape.w as f32 || v > shape.h as f32 {
            0.
        } else {
            soft.at(u, v)
        }
    })
}

/// What lies below the layer: drop shadow and outer glow.
pub(crate) fn under(img: &mut Work, shape: &Shape, style: &Value, k: f32) {
    let u = shape.w.max(shape.h) as f32 / 2000.;
    if let Some(p) = part(style, "shadow") {
        let s = cast(
            shape,
            p.n("angle"),
            p.n("distance") * u,
            p.n("size") * u,
            p.pc("spread"),
        );
        let (color, k) = (p.color("color"), p.pc("opacity") * k);
        lay(img, Blend::Multiply, |i| {
            (color, s.v[i] * (1. - shape.v[i]) * k)
        });
    }
    if let Some(p) = part(style, "outerGlow") {
        let s = cast(shape, 0., 0., p.n("size") * u, p.pc("spread").max(0.12));
        let (color, k) = (p.color("color"), p.pc("opacity") * k);
        lay(img, Blend::Screen, |i| {
            (color, (s.v[i] * 1.3).min(1.) * (1. - shape.v[i]) * k)
        });
    }
}

/// What lies on the layer: overlays, inner shadow and glow, satin, bevel, line.
pub(crate) fn over(img: &mut Work, shape: &Shape, style: &Value, k: f32) {
    let (w, h) = (shape.w, shape.h);
    let u = w.max(h) as f32 / 2000.;
    let a = &shape.v;
    if let Some(p) = part(style, "patternOverlay") {
        let kind = p.choice("pattern").to_owned();
        let size = (p.n("scale") * u).max(1.5);
        let (s, c) = p.n("angle").to_radians().sin_cos();
        let (color, k) = (p.color("color"), p.pc("opacity") * k);
        lay(img, Blend::Normal, |i| {
            let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
            let (x, y) = ((x * c + y * s) / size, (y * c - x * s) / size);
            (color, pattern(&kind, x, y, 1. / size) * a[i] * k)
        });
    }
    if let Some(p) = part(style, "gradientOverlay") {
        let (c1, c2) = (p.color("color1"), p.color("color2"));
        let (dx, dy) = direction(p.n("angle"));
        // The gradient spans the layer, not the whole photo.
        let bounds = a.iter().enumerate().filter(|(_, v)| **v > 0.02).fold(
            None,
            |b: Option<[f32; 2]>, (i, _)| {
                let t = (i % w) as f32 * dx + (i / w) as f32 * dy;
                Some(b.map_or([t, t], |b| [b[0].min(t), b[1].max(t)]))
            },
        );
        if let Some([from, to]) = bounds {
            let k = p.pc("opacity") * k;
            lay(img, Blend::Normal, |i| {
                let t = (i % w) as f32 * dx + (i / w) as f32 * dy;
                (
                    mix(c1, c2, ((t - from) / (to - from).max(1.)).clamp(0., 1.)),
                    a[i] * k,
                )
            });
        }
    }
    if let Some(p) = part(style, "colorOverlay") {
        let (color, k) = (p.color("color"), p.pc("opacity") * k);
        lay(img, Blend::Normal, |i| (color, a[i] * k));
    }
    if let Some(p) = part(style, "satin") {
        let (d, size) = (p.n("distance") * u, p.n("size") * u);
        let one = cast(shape, p.n("angle"), d, size, 0.);
        let two = cast(shape, p.n("angle") + 180., d, size, 0.);
        let (color, k) = (p.color("color"), p.pc("opacity") * k);
        lay(img, Blend::Multiply, |i| {
            (
                color,
                (1. - (one.v[i] - two.v[i]).abs() * 1.4).max(0.) * a[i] * k,
            )
        });
    }
    if let Some(p) = part(style, "innerGlow") {
        let s = cast(shape, 0., 0., p.n("size") * u, 0.);
        let (color, k) = (p.color("color"), p.pc("opacity") * k);
        lay(img, Blend::Screen, |i| {
            (color, ((1. - s.v[i]) * 1.8).min(1.) * a[i] * k)
        });
    }
    if let Some(p) = part(style, "innerShadow") {
        let s = cast(
            shape,
            p.n("angle"),
            p.n("distance") * u,
            p.n("size") * u,
            0.,
        );
        let (color, k) = (p.color("color"), p.pc("opacity") * k);
        lay(img, Blend::Multiply, |i| (color, (1. - s.v[i]) * a[i] * k));
    }
    if let Some(p) = part(style, "bevel") {
        let size = (p.n("size") * u).max(0.5);
        let mode = p.choice("mode");
        // Height rises over the width of the bevel from the outline inwards.
        let inner = distance(w, h, |i| a[i] < 0.5);
        let height = if mode == "inner" {
            Map {
                w,
                h,
                v: inner.par_iter().map(|d| (d / size).min(1.)).collect(),
            }
        } else {
            let outer = distance(w, h, |i| a[i] >= 0.5);
            let v = (0..a.len())
                .into_par_iter()
                .map(|i| {
                    let d = if a[i] >= 0.5 { inner[i] } else { -outer[i] };
                    if mode == "outer" {
                        (d / size + 1.).clamp(0., 1.)
                    } else {
                        (d / size * 0.5 + 0.5).clamp(0., 1.)
                    }
                })
                .collect();
            Map { w, h, v }
        };
        let height = height.blur(size * 0.22 + 0.4);
        let lift = p.pc("depth") * size;
        let (lx, ly) = direction(p.n("angle"));
        let (sin, cos) = p.n("altitude").to_radians().sin_cos();
        let (light, dark) = (p.pc("light") * k, p.pc("dark") * k);
        let lit: Vec<f32> = (0..a.len())
            .into_par_iter()
            .map(|i| {
                let (dx, dy) = height.slope(i % w, i / w);
                let (nx, ny) = (-dx * lift, -dy * lift);
                let n = (1. + nx * nx + ny * ny).sqrt();
                let inside = if mode == "inner" { a[i] } else { 1. };
                ((nx * lx + ny * ly) * cos + sin) / n * inside - sin * inside
            })
            .collect();
        lay(img, Blend::Screen, |i| {
            ([1.; 3], (lit[i] / (1. - sin).max(0.1)).max(0.) * light)
        });
        lay(img, Blend::Multiply, |i| {
            ([0.; 3], (-lit[i] / (sin + cos * 0.7)).max(0.) * dark)
        });
    }
    if let Some(p) = part(style, "stroke") {
        let size = (p.n("size") * u).max(0.7);
        let place = p.choice("position");
        let (out, inn) = match place {
            "inside" => (0., size),
            "center" => (size * 0.5, size * 0.5),
            _ => (size, 0.),
        };
        let outer = distance(w, h, |i| a[i] >= 0.5);
        let inner = distance(w, h, |i| a[i] < 0.5);
        let (color, k) = (p.color("color"), p.pc("opacity") * k);
        lay(img, Blend::Normal, |i| {
            // Half-covered pixels move the outline by a part of a pixel.
            let t = if a[i] >= 0.5 {
                let d = inner[i] - 1. + a[i];
                (inn - d + 0.5).clamp(0., 1.) * f32::from(inn > 0.)
                    + (1. - a[i]) * f32::from(inn == 0.)
            } else {
                let d = outer[i] - a[i];
                (out - d + 1.).clamp(0., 1.) * f32::from(out > 0.) + a[i] * f32::from(out == 0.)
            };
            (color, t.min(1.) * k)
        });
    }
}

/// Repeating patterns, 0..1, one repeat per unit. `px` is one pixel.
pub(crate) fn pattern(kind: &str, x: f32, y: f32, px: f32) -> f32 {
    let edge = |d: f32| (d / px + 0.5).clamp(0., 1.);
    let tri = |v: f32| (v.rem_euclid(1.) - 0.5).abs();
    match kind {
        "stripe" => edge(0.25 - tri(x)),
        "check" => {
            let on = (x.floor() as i32 + y.floor() as i32).rem_euclid(2) == 0;
            f32::from(on)
        }
        "grid" => edge(tri(x) - 0.44).max(edge(tri(y) - 0.44)),
        // Overlapping waves: each circle covers the ones in the rows above.
        "seigaiha" => {
            for row in (0..=2).rev() {
                let j = (y * 2.).floor() + row as f32;
                let shift = if (j as i32).rem_euclid(2) == 0 {
                    0.
                } else {
                    0.5
                };
                let cx = (x - shift).floor() + shift + 0.5;
                let r = (x - cx).hypot(y - (j * 0.5 + 0.5));
                if r <= 0.5 {
                    let ring = (r * 6.).rem_euclid(1.);
                    return edge((0.24 - (ring - 0.5).abs()) / 6.);
                }
            }
            0.
        }
        // Lines from the centre, corners and middles of rhombuses.
        "asanoha" => {
            let (u, v) = (x - y / 3f32.sqrt(), 2. * y / 3f32.sqrt());
            let (fu, fv) = (u.rem_euclid(1.), v.rem_euclid(1.));
            let up = fu + fv < 1.;
            let (a, b) = if up { (fu, fv) } else { (1. - fu, 1. - fv) };
            let c = 1. - a - b;
            let side = a.min(b).min(c);
            // Distance to the three lines that meet in the middle.
            let line = |p: f32, q: f32, r: f32| {
                if r <= p.max(q) + 1e-4 || p.min(q) >= r {
                    (p - q).abs()
                } else {
                    1.
                }
            };
            let mid = line(a, b, c).min(line(b, c, a)).min(line(a, c, b));
            edge(0.05 - side * 0.87).max(edge(0.045 - mid * 0.5))
        }
        _ => edge(0.28 - (x.rem_euclid(1.) - 0.5).hypot(y.rem_euclid(1.) - 0.5)),
    }
}
