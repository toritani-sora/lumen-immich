//! Bending, mirroring and moving the picture, and mosaics.
use super::{Cx, blur, tools::*};
use rayon::prelude::*;
use std::f32::consts::{PI, TAU};

pub(super) fn run(id: &str, pic: &Pic, cx: &Cx) -> Option<Pic> {
    let p = &cx.p;
    let (w, h) = (pic.w as f32, pic.h as f32);
    let short = w.min(h);
    Some(match id {
        "wave" => {
            let n = p.n("count") as u32;
            let (amp, length) = (cx.len("amp"), cx.len("length"));
            let (kh, kv) = (p.pc("h"), p.pc("v"));
            let kind = p.choice("kind").to_owned();
            let form = move |t: f32| match kind.as_str() {
                "triangle" => 4. * (t - (t + 0.5).floor()).abs() - 1.,
                "square" => {
                    if t.rem_euclid(1.) < 0.5 {
                        1.
                    } else {
                        -1.
                    }
                }
                _ => (t * TAU).sin(),
            };
            let waves: Vec<[f32; 5]> = (0..n)
                .map(|i| {
                    let r = |k| hash(i as i32, k, p.seed());
                    let l = length * (0.5 + r(1));
                    let a = r(2) * TAU;
                    [a.cos() / l, a.sin() / l, r(3), r(4), 0.4 + 0.6 * r(5)]
                })
                .collect();
            let k = amp / (n as f32).sqrt();
            pic.warp(|x, y| {
                let (mut dx, mut dy) = (0., 0.);
                for v in &waves {
                    let t = x * v[0] + y * v[1];
                    dx += form(t + v[2]) * v[4];
                    dy += form(t + v[3]) * v[4];
                }
                (x + dx * k * kh, y + dy * k * kv)
            })
        }
        "ripple" => {
            let size = match p.choice("size") {
                "s" => 14.,
                "l" => 90.,
                _ => 36.,
            } * cx.u;
            let k = p.pc("amount") * size * 0.22;
            pic.warp(|x, y| {
                let n = |s| clouds(x / size, y / size, s, 2) - 0.5;
                (x + n(3) * k * 2., y + n(9) * k * 2.)
            })
        }
        "ocean" => {
            let size = (8. + 10. * p.n("size")) * cx.u;
            let k = p.n("amount") * 3.4 * cx.u;
            pic.warp(|x, y| {
                let n = |s| clouds(x / size, y / size * 1.4, s, 3) - 0.5;
                (x + n(21) * k * 2., y + n(33) * k * 2.)
            })
        }
        "glass" => {
            let scale = p.pc("scale") * cx.u;
            let kind = p.choice("texture").to_owned();
            let tex = pic
                .gray()
                .make(|x, y| match kind.as_str() {
                    "blocks" => {
                        let (u, v) = (
                            (x / (60. * scale)).fract() - 0.5,
                            (y / (60. * scale)).fract() - 0.5,
                        );
                        1. - 2. * u.abs().max(v.abs())
                    }
                    "canvas" => weave(x / (9. * scale), y / (9. * scale)),
                    "lens" => {
                        let (u, v) = (
                            (x / (34. * scale)).fract() - 0.5,
                            (y / (34. * scale)).fract() - 0.5,
                        );
                        (0.25 - u * u - v * v).max(0.).sqrt() * 2.
                    }
                    _ => clouds(x / (16. * scale), y / (16. * scale), 5, 3),
                })
                .blur(p.n("smooth") * cx.u * 0.8);
            let k = p.n("amount") * 34. * cx.u * scale.max(cx.u * 0.5);
            pic.warp(|x, y| {
                let (dx, dy) = tex.slope(x as usize, y as usize);
                (
                    x + (dx * k).clamp(-60. * cx.u, 60. * cx.u),
                    y + (dy * k).clamp(-60. * cx.u, 60. * cx.u),
                )
            })
        }
        "polar" => {
            let (x0, y0) = (w * 0.5, h * 0.5);
            if p.choice("mode") == "to" {
                pic.warp(|x, y| {
                    let (u, v) = ((x - x0) / x0, (y - y0) / y0);
                    let a = u.atan2(-v).rem_euclid(TAU) / TAU;
                    (a * w, u.hypot(v).min(1.) * h)
                })
            } else {
                pic.warp(|x, y| {
                    let (a, r) = (x / w * TAU, y / h);
                    (x0 + a.sin() * r * x0, y0 - a.cos() * r * y0)
                })
            }
        }
        "pinch" => {
            let k = p.pc("amount");
            round(pic, cx, move |r| {
                let t = (r * PI * 0.5).sin().max(1e-4);
                (t.powf(-k * 0.75).clamp(0., 20.), 0.)
            })
        }
        "twirl" => {
            let a = p.n("angle").to_radians();
            round(pic, cx, move |r| (1., a * (1. - r) * (1. - r)))
        }
        "spherize" => {
            let k = p.pc("amount");
            let mode = p.choice("mode").to_owned();
            let bulge = move |r: f32| {
                let ball = if r < 1e-4 {
                    2. / PI
                } else {
                    r.asin() / (PI * 0.5) / r
                };
                let out = if r < 1e-4 {
                    PI * 0.5
                } else {
                    (r * PI * 0.5).sin() / r
                };
                if k >= 0. {
                    lerp(1., ball, k)
                } else {
                    lerp(1., out, -k)
                }
            };
            if mode == "both" {
                return Some(round(pic, cx, move |r| (bulge(r), 0.)));
            }
            let (x0, y0) = cx.centre(pic);
            let size = p.n("r") * short;
            pic.warp(|x, y| {
                let (dx, dy) = ((x - x0) / size, (y - y0) / size);
                let d = if mode == "h" { dx } else { dy };
                if d.abs() >= 1. {
                    return (x, y);
                }
                let g = bulge(d.abs());
                if mode == "h" {
                    (x0 + dx * g * size, y)
                } else {
                    (x, y0 + dy * g * size)
                }
            })
        }
        "zigzag" => {
            let (k, n) = (p.pc("amount"), p.n("ridges"));
            let mode = p.choice("mode").to_owned();
            round(pic, cx, move |r| {
                let s = ((1. - r) * n * PI).sin() * (1. - r) * k;
                match mode.as_str() {
                    "around" => (1., s * 0.8),
                    "out" => (1. + s * 0.6, 0.),
                    _ => (1. + s * 0.4, s * 0.4),
                }
            })
        }
        "shear" => {
            let (a, b, c) = (p.pc("a"), p.pc("b"), p.pc("c"));
            let wrap = p.choice("edge") == "wrap";
            pic.warp(|x, y| {
                let t = y / h;
                // A smooth curve through the three offsets.
                let m = 2. * b - (a + c) * 0.5;
                let d = (a * (1. - t) * (1. - t) + 2. * m * t * (1. - t) + c * t * t) * w * 0.5;
                let u = x - d;
                (if wrap { u.rem_euclid(w) } else { u }, y)
            })
        }
        "displace" => {
            let map = cx.other.as_ref()?;
            let (kh, kv) = (p.n("h") * cx.u, p.n("v") * cx.u);
            let (sx, sy) = (map.w as f32 / w, map.h as f32 / h);
            pic.warp(|x, y| {
                let c = map.at(x * sx, y * sy);
                (x + (c[0] - 0.5) * 2. * kh, y + (c[1] - 0.5) * 2. * kv)
            })
        }
        "lens-fix" => {
            let k = p.pc("distort") * 0.45;
            let (kv, kh) = (p.pc("vertical") * 0.5, p.pc("horizontal") * 0.5);
            let (s, c) = p.n("angle").to_radians().sin_cos();
            let zoom = 1. / p.pc("scale");
            let (red, blue) = (p.pc("red") * 0.006, p.pc("blue") * 0.006);
            let vig = p.pc("vignette");
            let (x0, y0, half) = (w * 0.5, h * 0.5, w.hypot(h) * 0.5);
            let find = move |x: f32, y: f32, more: f32| {
                let (u, v) = ((x - x0) / half * zoom, (y - y0) / half * zoom);
                let (u, v) = (u * c - v * s, u * s + v * c);
                let d = 1. + kv * v + kh * u;
                let (u, v) = (u / d.max(0.1), v / d.max(0.1));
                let r2 = u * u + v * v;
                let g = (1. + k * (r2 - 0.3 * k.signum().max(0.))) * more;
                (x0 + u * g * half, y0 + v * g * half)
            };
            let fringe = red != 0. || blue != 0.;
            let out = pic.make(|x, y| {
                let (u, v) = find(x, y, 1.);
                let mut c = pic.fine(u, v);
                if fringe {
                    let (a, b) = find(x, y, 1. + red);
                    c[0] = pic.fine(a, b)[0];
                    let (a, b) = find(x, y, 1. + blue);
                    c[2] = pic.fine(a, b)[2];
                }
                c
            });
            if vig == 0. {
                return Some(out);
            }
            out.map(|x, y, c| {
                let r2 = ((x as f32 - x0) / half).powi(2) + ((y as f32 - y0) / half).powi(2);
                let g = (vig * 1.6 * r2).exp2();
                c.map(|v| v * g)
            })
        }
        "wide" => {
            let k = p.pc("amount");
            let zoom = 1. / p.pc("scale");
            let mode = p.choice("mode").to_owned();
            let (x0, y0, half) = (w * 0.5, h * 0.5, w.hypot(h) * 0.5);
            // The angle at the corner that the correction is worked out for.
            let far = 1.05 * k.max(1e-3);
            pic.warp(|x, y| {
                let (u, v) = ((x - x0) / half * zoom, (y - y0) / half * zoom);
                let r = u.hypot(v);
                if r < 1e-5 {
                    return (x, y);
                }
                let (u, v) = match mode.as_str() {
                    "fisheye" => {
                        let g = (r * far.tan()).atan() / far / r;
                        (u * g, v * g)
                    }
                    "panorama" => {
                        let a = (u * far.tan()).atan();
                        (a / far, v * a.cos())
                    }
                    _ => {
                        let g = (2. * (r * (far * 0.5).tan()).atan()).tan() / far.tan() / r;
                        (u * g, v * g)
                    }
                };
                (x0 + u * half, y0 + v * half)
            })
        }
        "mirror" => {
            let t = p.n("pos");
            let mode = p.choice("mode").to_owned();
            pic.warp(|x, y| {
                let (mx, my) = (t * w, t * h);
                match mode.as_str() {
                    "left" if x > mx => ((2. * mx - x).max(0.), y),
                    "right" if x < mx => ((2. * mx - x).min(w), y),
                    "top" if y > my => (x, (2. * my - y).max(0.)),
                    "bottom" if y < my => (x, (2. * my - y).min(h)),
                    "quad" => (
                        if x > mx { (2. * mx - x).max(0.) } else { x },
                        if y > my { (2. * my - y).max(0.) } else { y },
                    ),
                    _ => (x, y),
                }
            })
        }
        "kaleido" => {
            let (x0, y0) = cx.centre(pic);
            let step = TAU / p.n("count").round().max(1.);
            let (turn, zoom) = (p.n("angle").to_radians(), 1. / p.n("zoom"));
            let fold = |v: f32, n: f32| {
                let t = v.rem_euclid(2. * n);
                if t > n { 2. * n - t } else { t }
            };
            pic.warp(|x, y| {
                let (dx, dy) = (x - w * 0.5, y - h * 0.5);
                let r = dx.hypot(dy) * zoom;
                let a = (dy.atan2(dx)).rem_euclid(step);
                let a = (if a > step * 0.5 { step - a } else { a }) + turn;
                (fold(x0 + r * a.cos(), w), fold(y0 + r * a.sin(), h))
            })
        }

        "mosaic" => {
            let size = cx.len("size").max(2.);
            let soft = pic.blur(size * 0.3);
            pic.make(|x, y| {
                soft.at(
                    ((x / size).floor() + 0.5) * size,
                    ((y / size).floor() + 0.5) * size,
                )
            })
        }
        "crystal" => {
            let size = cx.len("size").max(2.);
            let soft = pic.blur(size * 0.25);
            pic.make(|x, y| {
                let c = cell(x, y, size, 7);
                soft.at(c.x, c.y)
            })
        }
        "pointillize" => {
            let size = cx.len("size").max(2.);
            let soft = pic.blur(size * 0.25);
            let paper = p.color("color");
            pic.make(|x, y| {
                let c = cell(x, y, size, 13);
                let v = soft
                    .at(c.x, c.y)
                    .map(|v| v + (hash(c.id.0, c.id.1, 5) - 0.5) * 0.12);
                mix(
                    paper,
                    v,
                    1. - smooth(size * 0.46 - 1., size * 0.46 + 0.5, c.near),
                )
            })
        }
        "halftone" => {
            let size = cx.len("radius").max(2.);
            let turns = ["c", "m", "y", "k"].map(|k| p.n(k).to_radians().sin_cos());
            let soft = pic.blur(size * 0.3);
            pic.make(|x, y| {
                let mut out = [1.; 3];
                for (i, (s, c)) in turns.iter().enumerate() {
                    let (u, v) = ((x * c + y * s) / size, (y * c - x * s) / size);
                    let (cu, cv) = (u.floor() + 0.5, v.floor() + 0.5);
                    let at = soft.at((cu * c - cv * s) * size, (cu * s + cv * c) * size);
                    let k = 1. - at[0].max(at[1]).max(at[2]).clamp(0., 1.);
                    let ink = if i == 3 {
                        k
                    } else {
                        ((1. - at[i] - k) / (1. - k).max(1e-3)).clamp(0., 1.)
                    };
                    // The area of the dot is the amount of ink.
                    let r = (ink / PI).sqrt() * 1.12;
                    let d = (u - cu).hypot(v - cv);
                    let on = (((r - d) * size) + 0.5).clamp(0., 1.) * f32::from(ink > 0.004);
                    if i == 3 {
                        out = out.map(|v| v * (1. - on));
                    } else {
                        out[i] *= 1. - on;
                    }
                }
                out
            })
        }
        "facet" => paint(pic, (cx.len("size") * 1.5).max(1.5), 1.),
        "fragment" => {
            let d = cx.len("distance");
            pic.make(|x, y| {
                let mut sum = [0.; 3];
                for (i, j) in [(-1., -1.), (1., -1.), (-1., 1.), (1., 1.)] {
                    let c = pic.at(x + i * d * 0.7, y + j * d * 0.7);
                    for k in 0..3 {
                        sum[k] += c[k] * 0.25;
                    }
                }
                sum
            })
        }
        "mezzotint" => {
            let size = cx.len("size").max(1.);
            let kind = p.choice("kind").to_owned();
            pic.map(|x, y, c| {
                let (x, y) = (x as f32, y as f32);
                std::array::from_fn(|k| {
                    let s = 40 + k as u32;
                    let n = match kind.as_str() {
                        "lines" => noise(x / (size * 14.), y / size, s),
                        "strokes" => noise((x + y) / (size * 12.), (x - y) / (size * 1.2), s),
                        _ => hash((x / size) as i32, (y / size) as i32, s),
                    };
                    // Even out the values so that each tone keeps its area.
                    let n = if kind == "dots" {
                        n
                    } else {
                        smooth(0.12, 0.88, n)
                    };
                    f32::from(c[k] > n * 0.98 + 0.01)
                })
            })
        }

        "high-pass" => {
            let soft = pic.blur(cx.len("radius"));
            let mono = p.flag("mono");
            pic.map(|x, y, c| {
                let b = soft.px[y * pic.w + x];
                if mono {
                    [0.5 + luma(c) - luma(b); 3]
                } else {
                    std::array::from_fn(|k| 0.5 + c[k] - b[k])
                }
            })
        }
        "maximum" | "minimum" => maximum(
            pic,
            cx.len("radius").max(1.),
            p.flag("round"),
            id == "minimum",
        ),
        "offset" => {
            let (dx, dy) = ((p.pc("h") * w).round(), (p.pc("v") * h).round());
            let wrap = p.choice("edge") == "wrap";
            pic.make(|x, y| {
                let (u, v) = (x - dx, y - dy);
                if wrap {
                    pic.at(u.rem_euclid(w), v.rem_euclid(h))
                } else {
                    pic.at(u, v)
                }
            })
        }
        "custom" => {
            let rows =
                ["a", "b", "c", "d", "e"].map(|r| ["0", "1", "2", "3", "4"].map(|c| p.on(r, c)));
            let (scale, offset, step) = (
                1. / p.n("scale"),
                p.n("offset") / 255.,
                cx.len("step").max(1.),
            );
            pic.make(|x, y| {
                let mut sum = [0.; 3];
                for (j, row) in rows.iter().enumerate() {
                    for (i, k) in row.iter().enumerate().filter(|(_, k)| **k != 0.) {
                        let c = pic.at(x + (i as f32 - 2.) * step, y + (j as f32 - 2.) * step);
                        for n in 0..3 {
                            sum[n] += c[n] * k;
                        }
                    }
                }
                sum.map(|s| s * scale + offset)
            })
        }

        "chroma" => {
            let (k, lens) = (cx.len("amount"), p.choice("mode") == "lens");
            let (dx, dy) = direction(p.n("angle"));
            let half = w.hypot(h) * 0.5;
            pic.make(|x, y| {
                let (sx, sy) = if lens {
                    ((x - w * 0.5) / half * k, (y - h * 0.5) / half * k)
                } else {
                    (dx * k, dy * k)
                };
                let c = pic.at(x, y);
                [pic.at(x - sx, y - sy)[0], c[1], pic.at(x + sx, y + sy)[2]]
            })
        }
        "beauty" => {
            let k = p.pc("smooth");
            let soft = blur::surface(pic, (6. + 18. * k) * cx.u.max(0.35), 0.06 + 0.14 * k);
            let fine = pic.blur(1.6 * cx.u);
            let (texture, bright, tone) = (p.pc("texture"), p.pc("bright"), p.pc("tone"));
            let skin = p.flag("skin");
            let area = Map {
                w: pic.w,
                h: pic.h,
                v: pic.px.par_iter().map(|c| skin_of(*c)).collect(),
            }
            .blur(6. * cx.u);
            let mean = {
                let sum = pic.px.iter().zip(&area.v).fold([0f64; 4], |a, (c, k)| {
                    let k = f64::from(*k);
                    [
                        a[0] + f64::from(c[0]) * k,
                        a[1] + f64::from(c[1]) * k,
                        a[2] + f64::from(c[2]) * k,
                        a[3] + k,
                    ]
                });
                [0, 1, 2].map(|i| (sum[i] / sum[3].max(1e-6)) as f32)
            };
            let my = luma(mean);
            pic.map(|x, y, c| {
                let i = y * pic.w + x;
                let a = if skin {
                    smooth(0.1, 0.6, area.v[i])
                } else {
                    1.
                };
                if a <= 0. {
                    return c;
                }
                let (s, f) = (soft.px[i], fine.px[i]);
                let mut out: Px =
                    std::array::from_fn(|n| lerp(c[n], s[n] + (c[n] - f[n]) * texture * 1.4, k));
                let l = luma(out);
                let even: Px = std::array::from_fn(|n| l + (mean[n] - my));
                out = mix(out, even, tone * 0.7);
                let g = bright * l.clamp(0., 1.) * (1. - l.clamp(0., 1.)) * 1.2;
                mix(c, out.map(|v| v + g), a)
            })
        }
        _ => return None,
    })
}

/// Bend a disc around the centre: `f` gives, for a distance 0..1, how far out
/// the shown point lies and by which angle it is turned.
fn round(pic: &Pic, cx: &Cx, f: impl Fn(f32) -> (f32, f32) + Sync) -> Pic {
    let (x0, y0) = cx.centre(pic);
    let size = cx.p.n("r") * pic.w.min(pic.h) as f32;
    pic.warp(|x, y| {
        let (dx, dy) = (x - x0, y - y0);
        let r = dx.hypot(dy) / size;
        if r >= 1. {
            return (x, y);
        }
        let (g, a) = f(r);
        let (s, c) = a.sin_cos();
        (x0 + (dx * c - dy * s) * g, y0 + (dx * s + dy * c) * g)
    })
}
/// Threads going over and under, 0..1, one per unit.
pub(super) fn weave(x: f32, y: f32) -> f32 {
    let over = (x.floor() as i32 + y.floor() as i32).rem_euclid(2) == 0;
    let (u, v) = ((x.fract() - 0.5).abs(), (y.fract() - 0.5).abs());
    let (across, along) = if over { (v, u) } else { (u, v) };
    (1. - 4. * across * across) * (0.75 + 0.25 * (1. - 4. * along * along))
}
/// How much a colour looks like skin of any shade, 0..1.
pub(crate) fn skin_of(c: Px) -> f32 {
    let [h, s, l] = to_hsl(unit(c));
    let hue = if h > 180. { h - 360. } else { h };
    smooth(-18., 2., hue)
        * (1. - smooth(38., 56., hue))
        * smooth(0.1, 0.2, s)
        * (1. - smooth(0.85, 0.98, s))
        * smooth(0.1, 0.22, l)
        * (1. - smooth(0.9, 0.98, l))
}
