//! Blur, sharpening and noise.
use super::{Cx, tools::*};
use rayon::prelude::*;
use std::f32::consts::{PI, TAU};

pub(super) fn run(id: &str, pic: &Pic, cx: &Cx) -> Option<Pic> {
    let p = &cx.p;
    Some(match id {
        "gaussian" => pic.blur(cx.len("radius")),
        "box" => {
            let r = cx.len("radius").round().max(1.) as usize;
            Pic {
                px: box_blur(pic.w, pic.h, &pic.px, r),
                ..*pic
            }
        }
        "surface" => surface(pic, cx.len("radius"), p.n("threshold") / 255.),
        "motion" => {
            let d = direction(p.n("angle"));
            streak(pic, cx.len("distance") * 0.5, |_, _| d)
        }
        "radial" => {
            let (x0, y0) = cx.centre(pic);
            let amount = p.pc("amount");
            let spin = p.choice("mode") == "spin";
            let far = (pic.w as f32).hypot(pic.h as f32);
            pic.map(|x, y, c| {
                let (dx, dy) = (x as f32 + 0.5 - x0, y as f32 + 0.5 - y0);
                let r = dx.hypot(dy);
                let span = if spin {
                    r * amount * 0.6
                } else {
                    r * amount * 0.5
                };
                if span < 0.5 {
                    return c;
                }
                let n = (span * 0.75).ceil().clamp(4., 64.) as i32;
                let mut sum = [0.; 3];
                for i in 0..n {
                    // A little randomness turns bands into fine grain.
                    let t = (i as f32 + hash(x as i32, y as i32, 5)) / n as f32 - 0.5;
                    let v = if spin {
                        let (s, k) = (t * amount * 0.6).sin_cos();
                        pic.at(x0 + dx * k - dy * s, y0 + dx * s + dy * k)
                    } else {
                        let k = 1. - (t + 0.5) * amount * 0.5 * (r / far + 0.5).min(1.);
                        pic.at(x0 + dx * k, y0 + dy * k)
                    };
                    for c in 0..3 {
                        sum[c] += v[c];
                    }
                }
                sum.map(|s| s / n as f32)
            })
        }
        "shape" => {
            let kind = p.choice("shape").to_owned();
            kernel_blur(pic, cx.len("radius"), move |x, y| shape(&kind, x, y), None)
        }
        "lens" => {
            let blades: f32 = p.choice("blades").parse().unwrap_or(0.);
            let turn = p.n("angle").to_radians();
            let bright = Some((p.pc("bright") * 6., p.n("threshold") / 255.));
            kernel_blur(
                pic,
                cx.len("radius"),
                move |x, y| iris(blades, turn, x, y),
                bright,
            )
        }
        "average" => {
            let m = pic.mean();
            pic.map(|_, _, _| m)
        }
        "field" => {
            let at = |i: &str| {
                (
                    p.n(&format!("x{i}")),
                    p.n(&format!("y{i}")),
                    p.n(&format!("blur{i}")) * cx.u,
                )
            };
            let (a, b) = (at("1"), at("2"));
            let (dx, dy) = ((b.0 - a.0) * pic.w as f32, (b.1 - a.1) * pic.h as f32);
            let long = (dx * dx + dy * dy).max(1.);
            variable(pic, a.2.max(b.2), |x, y| {
                let t = ((x - a.0 * pic.w as f32) * dx + (y - a.1 * pic.h as f32) * dy) / long;
                lerp(a.2, b.2, smooth(0., 1., t))
            })
        }
        "iris" => {
            let inside = ellipse(pic, cx);
            let (blur, soft) = (cx.len("blur"), p.pc("soft"));
            variable(pic, blur, |x, y| {
                blur * smooth(1. - soft * 0.8, 1. + soft * 0.4 + 0.001, inside(x, y))
            })
        }
        "tilt" => {
            let (x0, y0) = cx.centre(pic);
            let (s, c) = p.n("angle").to_radians().sin_cos();
            let (blur, h) = (cx.len("blur"), pic.h as f32);
            let (band, soft) = (p.n("band") * 0.5, p.n("soft"));
            variable(pic, blur, |x, y| {
                let d = ((x - x0) * s + (y - y0) * c).abs() / h;
                blur * smooth(band, band + soft, d)
            })
        }
        "path" => {
            let (a, b) = (p.n("angle1"), p.n("angle2"));
            let (half, taper) = (cx.len("length") * 0.5, p.pc("taper"));
            let n = (half.ceil() as i32).clamp(2, 48);
            pic.map(|x, y, _| {
                let (dx, dy) = direction(lerp(a, b, x as f32 / pic.w as f32));
                let mut sum = [0.; 3];
                let mut total = 0.;
                for i in -n..=n {
                    let t = i as f32 / n as f32;
                    let k = 1. - taper * t.abs();
                    let v = pic.at(
                        x as f32 + 0.5 + dx * half * t,
                        y as f32 + 0.5 + dy * half * t,
                    );
                    total += k;
                    for c in 0..3 {
                        sum[c] += v[c] * k;
                    }
                }
                sum.map(|s| s / total.max(1e-3))
            })
        }
        "spin" => {
            let inside = ellipse(pic, cx);
            let (x0, y0) = cx.centre(pic);
            let (span, soft) = (p.n("angle").to_radians(), p.pc("soft"));
            pic.map(|x, y, c| {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let k = 1. - smooth(1. - soft - 0.001, 1., inside(px, py));
                if k <= 0. || span == 0. {
                    return c;
                }
                let (dx, dy) = (px - x0, py - y0);
                let n = (dx.hypot(dy) * span * 0.7).ceil().clamp(6., 90.) as i32;
                let mut sum = [0.; 3];
                for i in 0..n {
                    let t = ((i as f32 + hash(x as i32, y as i32, 5)) / n as f32 - 0.5) * span;
                    let (s, k) = t.sin_cos();
                    let v = pic.at(x0 + dx * k - dy * s, y0 + dx * s + dy * k);
                    for c in 0..3 {
                        sum[c] += v[c];
                    }
                }
                mix(c, sum.map(|s| s / n as f32), k)
            })
        }

        "usm" => {
            let soft = pic.blur(cx.len("radius"));
            let (k, t) = (p.pc("amount"), p.n("threshold") / 255.);
            pic.map(|x, y, c| {
                let b = soft.px[y * pic.w + x];
                let keep = if t > 0. {
                    smooth(t * 0.7, t * 1.3, (luma(c) - luma(b)).abs())
                } else {
                    1.
                };
                std::array::from_fn(|i| c[i] + (c[i] - b[i]) * k * keep)
            })
        }
        "smart-sharpen" => {
            let r = cx.len("radius");
            let soft = match p.choice("remove") {
                "gaussian" => pic.blur(r),
                "motion" => {
                    let d = direction(p.n("angle"));
                    streak(pic, r * 1.5, |_, _| d)
                }
                // Too small for a disc of whole pixels.
                _ if r < 1.2 => pic.blur(r),
                _ => kernel_blur(pic, r * 1.4, |x, y| f32::from(x * x + y * y <= 1.), None),
            };
            let edge = pic.gray().edges(r.max(0.8)).blur(1.);
            let (k, noise) = (p.pc("amount"), p.pc("noise"));
            let (sh, hl) = (p.pc("shadow"), p.pc("highlight"));
            pic.map(|x, y, c| {
                let i = y * pic.w + x;
                let (l, b) = (luma(c), luma(soft.px[i]));
                let calm = lerp(1., smooth(0., 0.12, edge.v[i]), noise);
                let part = (1. - sh * (1. - smooth(0., 0.5, l))) * (1. - hl * smooth(0.5, 1., l));
                let d = (l - b) * k * calm * part;
                // Soft limit against halos.
                let d = d / (1. + d.abs() * 2.);
                c.map(|v| v + d)
            })
        }
        "sharpen-edges" => {
            let r = cx.len("radius");
            let soft = pic.blur(r);
            let edge = pic.gray().edges(r.max(1.)).blur(r);
            let k = p.pc("amount");
            pic.map(|x, y, c| {
                let i = y * pic.w + x;
                let e = smooth(0.04, 0.2, edge.v[i]) * k;
                std::array::from_fn(|n| c[n] + (c[n] - soft.px[i][n]) * e)
            })
        }

        "add-noise" => {
            let (k, mono) = (p.pc("amount") * 0.5, p.flag("mono"));
            let (bell, size) = (p.choice("dist") == "gauss", (cx.len("size") * 0.7).max(1.));
            pic.map(|x, y, c| {
                let g = |s| grain(x as f32, y as f32, size, s, bell) * k;
                if mono {
                    let d = g(1);
                    c.map(|v| v + d)
                } else {
                    [c[0] + g(1), c[1] + g(2), c[2] + g(3)]
                }
            })
        }
        "median" => median(pic, cx.len("radius").max(1.)),
        "dust" => {
            let m = median(pic, cx.len("radius").max(1.));
            let t = p.n("threshold") / 255.;
            pic.map(|x, y, c| {
                let b = m.px[y * pic.w + x];
                let d = (0..3).map(|k| (c[k] - b[k]).abs()).fold(0., f32::max);
                mix(
                    c,
                    b,
                    if t > 0. {
                        smooth(t * 0.8, t * 1.2 + 0.004, d)
                    } else {
                        1.
                    },
                )
            })
        }
        "despeckle" => {
            let (k, detail, color) = (p.pc("strength"), p.pc("detail"), p.pc("color"));
            let calm = surface(pic, 2. + 6. * k, 0.03 + 0.1 * k * (1.3 - detail));
            let chroma = surface(pic, 4. + 14. * color, 0.2);
            pic.map(|x, y, c| {
                let i = y * pic.w + x;
                let l = lerp(luma(c), luma(calm.px[i]), k);
                let (a, b) = (luma(c), luma(chroma.px[i]));
                std::array::from_fn(|n| l + lerp(c[n] - a, chroma.px[i][n] - b, color))
            })
        }
        "deblock" => {
            let k = p.pc("strength");
            let flat = surface(pic, 3. + 4. * k, 0.02 + 0.07 * k);
            pic.map(|x, y, c| mix(c, flat.px[y * pic.w + x], 0.4 + 0.6 * k))
        }
        _ => return None,
    })
}

/// How far outside the ellipse of x, y, r, ratio and angle a point is: 1 on it.
pub(super) fn ellipse<'a>(pic: &Pic, cx: &'a Cx) -> impl Fn(f32, f32) -> f32 + Sync + use<'a> {
    let (x0, y0) = cx.centre(pic);
    let r = cx.p.n("r") * pic.w.min(pic.h) as f32;
    let ratio = cx.p.n("ratio").max(0.05).sqrt();
    let (s, c) = cx.p.n("angle").to_radians().sin_cos();
    move |x, y| {
        let (dx, dy) = (x - x0, y - y0);
        let u = (dx * c - dy * s) / (r * ratio);
        let v = (dx * s + dy * c) / (r / ratio);
        u.hypot(v)
    }
}

/// A blur whose width differs by place, from a stack of ready blurs.
pub(super) fn variable(pic: &Pic, most: f32, sigma: impl Fn(f32, f32) -> f32 + Sync) -> Pic {
    if most < 0.2 {
        return pic.clone();
    }
    let mut widths = vec![most];
    while widths[widths.len() - 1] > 0.8 && widths.len() < 7 {
        widths.push(widths[widths.len() - 1] * 0.5);
    }
    widths.reverse();
    let stack: Vec<Pic> = widths.iter().map(|s| pic.blur(*s)).collect();
    pic.map(|x, y, c| {
        let s = sigma(x as f32 + 0.5, y as f32 + 0.5);
        let i = y * pic.w + x;
        if s <= widths[0] {
            return mix(c, stack[0].px[i], (s / widths[0]).max(0.));
        }
        for n in 1..widths.len() {
            if s <= widths[n] {
                let t = (s - widths[n - 1]) / (widths[n] - widths[n - 1]);
                return mix(stack[n - 1].px[i], stack[n].px[i], t);
            }
        }
        stack[stack.len() - 1].px[i]
    })
}

/// Blur within areas of similar colour (guided filter per channel).
pub(super) fn surface(pic: &Pic, radius: f32, threshold: f32) -> Pic {
    let r = radius.round().max(1.) as usize;
    let eps = (threshold * threshold * 0.25).max(1e-6);
    let both: Vec<[f32; 6]> = pic
        .px
        .par_iter()
        .map(|c| [c[0], c[1], c[2], c[0] * c[0], c[1] * c[1], c[2] * c[2]])
        .collect();
    let m = box_blur(pic.w, pic.h, &both, r);
    let ab: Vec<[f32; 6]> = m
        .par_iter()
        .map(|m| {
            // One strength for the three channels keeps edges free of tints.
            let var = (0..3)
                .map(|k| (m[k + 3] - m[k] * m[k]).max(0.))
                .fold(0., f32::max);
            let a = var / (var + eps);
            [a, a, a, m[0] * (1. - a), m[1] * (1. - a), m[2] * (1. - a)]
        })
        .collect();
    let ab = box_blur(pic.w, pic.h, &ab, r);
    pic.map(|x, y, c| {
        let v = ab[y * pic.w + x];
        std::array::from_fn(|k| v[k] * c[k] + v[k + 3])
    })
}

/// Convolution with a shape of radius 1, worked out on a reduced copy when
/// the shape is large. `bright` lifts highlights first: (gain, threshold).
pub(super) fn kernel_blur(
    pic: &Pic,
    radius: f32,
    inside: impl Fn(f32, f32) -> f32 + Sync,
    bright: Option<(f32, f32)>,
) -> Pic {
    const SPAN: f32 = 9.;
    if radius < 0.7 {
        return pic.clone();
    }
    let step = (radius / SPAN).ceil().max(1.) as usize;
    let (w, h) = (pic.w.div_ceil(step), pic.h.div_ceil(step));
    let small = if step == 1 {
        pic.clone()
    } else {
        let mean = box_blur(pic.w, pic.h, &pic.px, step / 2);
        let mut px = vec![[0.; 3]; w * h];
        px.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, c) in row.iter_mut().enumerate() {
                let (u, v) = (
                    (x * step + step / 2).min(pic.w - 1),
                    (y * step + step / 2).min(pic.h - 1),
                );
                *c = mean[v * pic.w + u];
            }
        });
        Pic { w, h, px }
    };
    let weight = |c: Px| match bright {
        Some((gain, t)) if gain > 0. => 1. + gain * smooth(t - 0.1, t + 0.1, luma(c)),
        _ => 1.,
    };
    let r = radius / step as f32;
    let n = r.ceil() as i32;
    let mut points = vec![];
    for j in -n..=n {
        for i in -n..=n {
            // Four samples per pixel give the shape smooth borders.
            let mut k = 0.;
            for (a, b) in [(-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25), (0.25, 0.25)] {
                k += inside((i as f32 + a) / r, (j as f32 + b) / r);
            }
            if k > 0. {
                points.push((i as isize, j as isize, k));
            }
        }
    }
    if points.is_empty() {
        return pic.clone();
    }
    let out = small.map(|x, y, _| {
        let mut sum = [0.; 3];
        let mut total = 0.;
        for (i, j, k) in &points {
            let c = small.get(x as isize + i, y as isize + j);
            let k = k * weight(c);
            total += k;
            for n in 0..3 {
                sum[n] += c[n] * k;
            }
        }
        sum.map(|s| s / total)
    });
    if step == 1 {
        return out;
    }
    let s = 1. / step as f32;
    pic.make(|x, y| out.at(x * s, y * s))
}

fn iris(blades: f32, turn: f32, x: f32, y: f32) -> f32 {
    let r = x.hypot(y);
    if blades < 3. {
        return f32::from(r <= 1.);
    }
    let a = (y.atan2(x) + turn).rem_euclid(TAU / blades) - PI / blades;
    f32::from(r * a.cos() <= (PI / blades).cos())
}
fn shape(kind: &str, x: f32, y: f32) -> f32 {
    let r = x.hypot(y);
    let hit = match kind {
        "ring" => (0.68..=1.).contains(&r),
        "hexagon" => return iris(6., 0., x, y),
        "star" => {
            let a = (x.atan2(-y)).rem_euclid(TAU / 5.);
            let a = (a - PI / 5.).abs() / (PI / 5.);
            r <= lerp(0.45, 1., a * a)
        }
        "heart" => {
            let (u, v) = (x * 1.25, 0.25 - y * 1.2);
            let q = u * u + v * v - 1. + 0.35;
            q * q * q - u * u * v * v * v <= 0.
        }
        "cross" => x.abs().min(y.abs()) <= 0.28 && x.abs().max(y.abs()) <= 1.,
        "diamond" => x.abs() + y.abs() <= 1.,
        _ => r <= 1.,
    };
    f32::from(hit)
}
