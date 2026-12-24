//! Drawn pictures and light: clouds, flares, flames, trees, frames, film.
use super::{Cx, tools::*};
use rayon::prelude::*;
use std::f32::consts::{PI, TAU};

fn screen(a: Px, b: Px) -> Px {
    [0, 1, 2].map(|k| 1. - (1. - a[k].min(1.)) * (1. - b[k].clamp(0., 1.)))
}
fn add(a: Px, b: Px, k: f32) -> Px {
    [0, 1, 2].map(|i| a[i] + b[i] * k)
}

pub(super) fn run(id: &str, pic: &Pic, cx: &Cx) -> Option<Pic> {
    let p = &cx.p;
    let (w, h) = (pic.w as f32, pic.h as f32);
    let short = w.min(h);
    Some(match id {
        "clouds" | "clouds-diff" => {
            let size = cx.len("size").max(1.);
            let seed = p.seed();
            let at = |x: f32, y: f32| smooth(0.22, 0.78, clouds(x / size, y / size, seed, 7));
            if id == "clouds" {
                let (a, b) = (p.color("color1"), p.color("color2"));
                pic.make(|x, y| mix(b, a, at(x, y)))
            } else {
                pic.map(|x, y, c| {
                    let n = at(x as f32, y as f32);
                    c.map(|v| (v - n).abs())
                })
            }
        }
        "fibers" => {
            let (a, b) = (p.color("color1"), p.color("color2"));
            let (long, seed) = ((1200. / p.n("variance")) * cx.u, p.seed());
            let k = p.n("strength");
            pic.make(|x, y| {
                let bend =
                    (clouds(x / (300. * cx.u), y / (300. * cx.u), seed + 9, 2) - 0.5) * 60. * cx.u;
                let n = clouds((x + bend) / (3. * cx.u).max(1.), y / long, seed, 4);
                let t = 0.5 + (n - 0.5) * (1. + k * 0.35);
                mix(b, a, t.clamp(0., 1.))
            })
        }
        "flare" => {
            let (x0, y0) = cx.centre(pic);
            let k = p.pc("bright");
            let kind = p.choice("kind").to_owned();
            // Ghosts: place along the line through the centre, size, colour.
            let ghosts: &[(f32, f32, Px)] = match kind.as_str() {
                "wide" => &[
                    (0.45, 0.05, [0.5, 0.7, 0.3]),
                    (1.2, 0.09, [0.2, 0.5, 0.6]),
                    (1.55, 0.04, [0.7, 0.4, 0.2]),
                    (1.9, 0.16, [0.2, 0.3, 0.6]),
                ],
                "tele" => &[(0.7, 0.025, [0.6, 0.5, 0.3]), (1.6, 0.06, [0.3, 0.5, 0.5])],
                "cinema" => &[(1.3, 0.05, [0.2, 0.4, 0.9]), (1.8, 0.08, [0.2, 0.5, 0.9])],
                _ => &[
                    (0.35, 0.03, [0.6, 0.5, 0.2]),
                    (0.6, 0.06, [0.3, 0.6, 0.3]),
                    (1.15, 0.035, [0.7, 0.3, 0.2]),
                    (1.4, 0.1, [0.25, 0.45, 0.3]),
                    (1.7, 0.05, [0.3, 0.3, 0.8]),
                    (2.05, 0.18, [0.35, 0.2, 0.4]),
                ],
            };
            pic.map(|x, y, c| {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let (dx, dy) = ((px - x0) / short, (py - y0) / short);
                let r = dx.hypot(dy);
                let a = dy.atan2(dx);
                let mut l = [0.; 3];
                let core = (-r * r * 1400. / k.max(0.2)).exp() * 1.4
                    + 0.035 / (r + 0.03) * smooth(0.9, 0., r);
                l = add(l, [1., 0.95, 0.86], core);
                let ray =
                    (a * 6.).sin().abs().powf(18.) + 0.5 * (a * 17. + 1.).sin().abs().powf(30.);
                l = add(l, [1., 0.9, 0.75], ray * 0.22 * (-r * 5.).exp());
                let halo = (-((r - 0.34) / 0.03).powi(2)).exp();
                l = add(l, [0.5, 0.28, 0.14], halo * 0.28);
                if kind == "cinema" {
                    let line = (-(dy / 0.004).powi(2)).exp() * (-dx.abs() * 1.4).exp();
                    l = add(
                        l,
                        [0.35, 0.6, 1.],
                        line * 1.2 + 0.25 * (-(dy / 0.03).powi(2)).exp() * (-dx.abs() * 2.).exp(),
                    );
                }
                for (t, size, color) in ghosts {
                    let (gx, gy) = (x0 + (w * 0.5 - x0) * t, y0 + (h * 0.5 - y0) * t);
                    let d = ((px - gx) / short).hypot((py - gy) / short) / size;
                    let ring = smooth(1., 0.92, d) * (0.35 + 0.65 * smooth(0.4, 1., d));
                    l = add(l, *color, ring * 0.32);
                }
                screen(c, l.map(|v| 1. - (-v * k).exp()))
            })
        }
        "lighting" => {
            let (x0, y0) = cx.centre(pic);
            let size = p.n("r") * short;
            let (lx, ly) = direction(p.n("angle"));
            let kind = p.choice("kind").to_owned();
            let (power, ambient) = (p.pc("power"), p.pc("ambient"));
            let (color, height, gloss) = (p.color("color"), p.pc("height"), p.pc("gloss"));
            let bumps = (height > 0.).then(|| pic.gray().blur(1.2 * cx.u));
            pic.map(|x, y, c| {
                let (dx, dy) = (x as f32 + 0.5 - x0, y as f32 + 0.5 - y0);
                let amount = match kind.as_str() {
                    "infinite" => 1.,
                    "point" => (1. - smooth(0., 1., dx.hypot(dy) / size)).powf(1.2),
                    _ => {
                        // An ellipse, longer in the direction of the beam.
                        let (u, v) = (dx * lx + dy * ly, dx * ly - dy * lx);
                        let d = ((u / (size * 1.35)).powi(2) + (v / (size * 0.75)).powi(2)).sqrt();
                        1. - smooth(0.25, 1., d)
                    }
                };
                let mut shade = 1.;
                let mut shine = 0.;
                if let Some(b) = &bumps {
                    let (sx, sy) = b.slope(x, y);
                    let k = height * 26. / cx.u.max(0.4) * 0.6;
                    let (nx, ny) = (-sx * k, -sy * k);
                    let n = (1. + nx * nx + ny * ny).sqrt();
                    let (ux, uy) = if kind == "point" {
                        let d = dx.hypot(dy).max(1.);
                        (-dx / d, -dy / d)
                    } else {
                        (lx, ly)
                    };
                    let facing = (nx * ux + ny * uy + 0.75) / n / 1.25;
                    shade = (facing / 0.6).max(0.);
                    shine = facing.max(0.).powf(24.) * gloss;
                }
                let light =
                    color.map(|v| ((1. + ambient) + amount * power * 1.6 * v).max(0.) * shade);
                std::array::from_fn(|i| {
                    c[i] * light[i]
                        + (shine + gloss * 0.12 * amount * c[i] * c[i])
                            * power.max(0.)
                            * amount
                            * color[i]
                })
            })
        }
        "flame" => {
            let (x0, y0) = cx.centre(pic);
            let (fw, fh) = (p.n("width") * short * 0.5, p.n("height") * short);
            let (turb, seed) = (p.pc("turb"), p.seed());
            let tint = p.color("color");
            pic.map(|x, y, c| {
                let t = (y0 - y as f32) / fh;
                if !(-0.05..=1.3).contains(&t) {
                    return c;
                }
                let s = fw.max(fh * 0.12);
                let (nx, ny) = ((x as f32 - x0) / s, (y as f32 - y0) / s);
                // Tongues stretch upwards and swing more near the top.
                let sway =
                    (clouds(nx * 0.9, ny * 0.7, seed, 3) - 0.5) * 2.2 * turb * (0.25 + t.max(0.));
                let lick = clouds(nx * 1.7 + 5., ny * 0.8, seed + 40, 4);
                let u = ((x as f32 - x0) / fw + sway).abs();
                let body = (1. - t.max(0.)).max(0.).powf(0.65)
                    * (0.55 + 0.45 * smooth(0., 0.12, t + 0.05));
                let heat = (body - u) * 1.5 + (lick - 0.55) * (0.5 + turb) * 1.4 - 0.35 * t.max(0.);
                let heat = heat * smooth(-0.05, 0.04, t);
                if heat <= 0. {
                    return c;
                }
                let v = heat.min(1.3);
                let glow: Px = std::array::from_fn(|k| {
                    let deep = tint[k] * tint[k];
                    let hot = lerp(tint[k], 1., smooth(0.55, 1.2, v) * [1., 0.95, 0.7][k]);
                    lerp(deep, hot, smooth(0.05, 0.7, v)) * smooth(0., 0.35, v)
                });
                screen(c, glow.map(|g| g * 1.05))
            })
        }
        "tree" => tree(pic, cx),
        "frame" => frame(pic, cx),
        "leak" => {
            let (dx, dy) = direction(p.n("angle"));
            let (k, size, seed) = (p.pc("amount"), p.pc("size"), p.seed());
            let (a, b) = (p.color("color1"), p.color("color2"));
            let reach = (w * dx.abs() + h * dy.abs()) * 0.5;
            pic.map(|x, y, c| {
                let (u, v) = (x as f32 - w * 0.5, y as f32 - h * 0.5);
                let along = (u * dx + v * dy) / reach;
                let side = (u * dy - v * dx) / short;
                let n = clouds(side * 1.4 + 3., along * 0.6, seed, 3);
                let t = smooth(1. - 2. * size * (0.4 + n), 1.05, along);
                let hot = mix(a, b, smooth(0.3, 0.95, t));
                screen(c, hot.map(|v| v * t * k * (0.6 + 0.6 * n)))
            })
        }
        "rays" => {
            let (x0, y0) = cx.centre(pic);
            let (k, level, long) = (p.pc("amount"), p.n("level") / 255., p.pc("length"));
            let color = p.color("color");
            let mut light = pic
                .gray()
                .map(|v| smooth(level - 0.12, level + 0.12, v) * v);
            // Ever finer steps towards the light. They are ratios of the way,
            // so the passes fill each other's gaps everywhere alike.
            let reach = -(1. - long.min(1.) * 0.9).ln();
            for step in 0..3 {
                let n = 12;
                let part = reach / 12f32.powi(step) / n as f32;
                let steps: Vec<f32> = (0..n).map(|i| (-part * i as f32).exp()).collect();
                let total: f32 = steps.iter().sum();
                let from = light.clone();
                light = from.make(|x, y| {
                    let (dx, dy) = (x - x0, y - y0);
                    steps
                        .iter()
                        .map(|k| from.at(x0 + dx * k, y0 + dy * k) * k)
                        .sum::<f32>()
                        / total
                });
            }
            pic.map(|x, y, c| screen(c, color.map(|v| v * light.v[y * pic.w + x] * k * 1.6)))
        }
        "mist" => {
            let (k, fade) = (p.pc("amount"), p.pc("fade"));
            let soft = pic.blur(cx.len("radius"));
            let near = pic.blur(cx.len("radius") * 0.2);
            pic.map(|x, y, c| {
                let i = y * pic.w + x;
                let halo = mix(near.px[i], soft.px[i], 0.6);
                let lit = screen(c, halo.map(|v| v * v * 0.55));
                let v = mix(c, mix(lit, halo, 0.35), k);
                let lift = luma(soft.px[i]).max(0.05) * 0.22 * fade;
                v.map(|v| lift + v * (1. - lift))
            })
        }
        "vignette" => {
            let (x0, y0) = cx.centre(pic);
            let (k, r, soft) = (p.pc("amount"), p.n("r"), p.pc("soft"));
            let (round, color) = (p.pc("round"), p.color("color"));
            pic.map(|x, y, c| {
                let (dx, dy) = ((x as f32 + 0.5 - x0).abs(), (y as f32 + 0.5 - y0).abs());
                let (hx, hy) = (
                    lerp(w, short, round * 0.5) * 0.5,
                    lerp(h, short, round * 0.5) * 0.5,
                );
                let n = lerp(6., 2., round.sqrt());
                let d = ((dx / hx).powf(n) + (dy / hy).powf(n)).powf(1. / n) / r;
                let t = smooth(1. - soft * 0.7, 1. + soft * 0.7, d) * k.abs();
                if k < 0. {
                    mix(c, color, t)
                } else {
                    screen(c, [t * 0.9; 3])
                }
            })
        }
        "film-damage" => {
            let seed = p.seed();
            let (dust, scratch, fade) = (p.pc("dust"), p.pc("scratch"), p.pc("fade"));
            let (g, vig) = (p.pc("grain"), p.pc("vignette"));
            pic.map(|x, y, c| {
                let (fx, fy) = (x as f32, y as f32);
                let mut v = c;
                let l = luma(v);
                let old = [l * 0.92 + 0.09, l * 0.8 + 0.07, l * 0.58 + 0.06];
                v = mix(v, mix(v, old, 0.75), fade).map(|v| v * (1. - 0.08 * fade) + 0.05 * fade);
                let n = grain(fx, fy, (1.6 * cx.u).max(1.), seed, true);
                v = v.map(|v| v + n * 0.09 * g);
                for i in 0..7 {
                    let s = hash(i, 1, seed);
                    if s > scratch {
                        continue;
                    }
                    let sx = hash(i, 2, seed) * w
                        + (noise(fy / (160. * cx.u), i as f32, seed) - 0.5) * 9. * cx.u;
                    let on = noise(fy / (240. * cx.u), 9. + i as f32, seed) > 0.35;
                    let t = (1. - (fx - sx).abs() / (0.9 * cx.u).max(0.7)).max(0.);
                    if on {
                        v = mix(v, [if i % 3 == 0 { 0.05 } else { 0.95 }; 3], t * 0.7);
                    }
                }
                let size = 60. * cx.u;
                let d = cell(fx, fy, size, seed + 3);
                if hash(d.id.0, d.id.1, seed + 8) < dust * 0.45 {
                    let r = size * (0.02 + 0.06 * hash(d.id.0, d.id.1, seed + 9));
                    let t = smooth(
                        r + 1.,
                        r * 0.4,
                        d.near + (noise(fx / 3., fy / 3., seed) - 0.5) * r,
                    );
                    let white = hash(d.id.0, d.id.1, seed + 10) > 0.4;
                    v = mix(v, [if white { 0.96 } else { 0.06 }; 3], t * 0.85);
                }
                let r = ((fx / w - 0.5).hypot(fy / h - 0.5) * 1.41).powi(2);
                v.map(|v| v * (1. - 0.75 * vig * smooth(0.25, 1., r)))
            })
        }
        "scanlines" => {
            let seed = p.seed();
            let pitch = cx.len("pitch").max(2.);
            let (lines, shift, jitter) = (p.pc("lines"), cx.len("shift"), cx.len("jitter"));
            let k = p.pc("noise");
            pic.make(|x, y| {
                let row = (y / pitch).floor();
                let tear = smooth(0.72, 0.95, noise(row / 9., 3., seed));
                let dx = (hash(row as i32, 1, seed) - 0.5) * jitter * (0.3 + 3. * tear);
                let y1 = pic.at(x + dx, y);
                let l = luma(y1);
                // Colour is coarser than brightness and lags behind it.
                let mut soft = [0.; 3];
                for i in 0..6 {
                    let c = pic.at(x + dx - shift * i as f32 / 3., y);
                    soft = add(soft, c, 1. / 6.);
                }
                let sl = luma(soft);
                let n = grain(x, y, (1.4 * cx.u).max(1.), seed, true) * 0.14 * k;
                let dark = 1. - lines * 0.65 * (0.5 - 0.5 * (y / pitch * TAU).cos());
                std::array::from_fn(|i| (l + (soft[i] - sl) * 1.15 + n) * dark)
            })
        }
        _ => return None,
    })
}

/// A branch or leaf to draw, in pixels.
struct Stick {
    a: (f32, f32),
    b: (f32, f32),
    wide: f32,
    thin: f32,
}
fn tree(pic: &Pic, cx: &Cx) -> Pic {
    let p = &cx.p;
    let (x0, y0) = cx.centre(pic);
    let short = pic.w.min(pic.h) as f32;
    let (spread, seed) = (p.n("spread").to_radians(), p.seed());
    let mut sticks: Vec<Stick> = vec![];
    let mut leaves: Vec<(f32, f32, f32, i32)> = vec![];
    let trunk = p.n("height") * short * 0.27;
    let density = p.pc("leaves");
    // Grow level by level; every branch splits into two or three.
    let mut tips = vec![(x0, y0, -PI * 0.5, trunk, trunk * 0.16)];
    let mut n = 0;
    for level in 0..8 {
        let mut next = vec![];
        for (x, y, a, long, wide) in tips {
            n += 1;
            let r = |k| hash(n, k, seed) - 0.5;
            let long = long * (1. + 0.35 * r(1));
            let (ex, ey) = (x + a.cos() * long, y + a.sin() * long);
            sticks.push(Stick {
                a: (x, y),
                b: (ex, ey),
                wide,
                thin: wide * 0.72,
            });
            if level >= 4 {
                for i in 0..3 {
                    let k = hash(n, 20 + i, seed);
                    if hash(n, 30 + i, seed) < density {
                        let (sx, sy) = (r(40 + i) * long * 1.7, r(50 + i) * long * 1.7);
                        leaves.push((
                            x + (ex - x) * k + sx,
                            y + (ey - y) * k + sy,
                            short * 0.0075 * (0.6 + k),
                            n + i,
                        ));
                    }
                }
            }
            let sides: &[f32] = if hash(n, 3, seed) > 0.62 {
                &[-1., 0.1, 1.]
            } else {
                &[-1., 1.]
            };
            for (i, s) in sides.iter().enumerate() {
                let turn = s * spread * (0.75 + 0.5 * hash(n, 5 + i as i32, seed)) + r(9) * 0.25;
                // Branches bend back towards the light.
                let to = a + turn;
                let to = to + (-PI * 0.5 - to) * 0.08;
                next.push((
                    ex,
                    ey,
                    to,
                    long * (0.7 + 0.1 * r(12 + i as i32)),
                    wide * 0.66,
                ));
            }
        }
        tips = next;
    }
    let (green, bark) = (p.color("color"), p.color("bark"));
    let mut out = pic.clone();
    // Draw by rows, each with only what crosses it.
    const BAND: usize = 32;
    out.px
        .par_chunks_mut(pic.w * BAND)
        .enumerate()
        .for_each(|(b, part)| {
            let (top, bottom) = ((b * BAND) as f32, ((b + 1) * BAND) as f32);
            let w = pic.w;
            for s in &sticks {
                let r = s.wide * 0.5 + 1.;
                if s.a.1.max(s.b.1) + r < top || s.a.1.min(s.b.1) - r > bottom {
                    continue;
                }
                let (dx, dy) = (s.b.0 - s.a.0, s.b.1 - s.a.1);
                let ll = (dx * dx + dy * dy).max(1e-3);
                let from = (s.a.0.min(s.b.0) - r).max(0.) as usize;
                let to = ((s.a.0.max(s.b.0) + r).max(0.) as usize).min(w - 1);
                for (j, row) in part.chunks_mut(w).enumerate() {
                    let y = top + j as f32 + 0.5;
                    for (x, c) in row.iter_mut().enumerate().take(to + 1).skip(from) {
                        let (px, py) = (x as f32 + 0.5 - s.a.0, y - s.a.1);
                        let t = ((px * dx + py * dy) / ll).clamp(0., 1.);
                        let d = (px - dx * t).hypot(py - dy * t);
                        let wide = lerp(s.wide, s.thin, t) * 0.5;
                        let k = (wide - d + 0.5).clamp(0., 1.) * (wide * 2.).min(1.);
                        if k > 0. {
                            let side = (px * dy - py * dx) / ll.sqrt() / wide.max(0.5);
                            let grainy = noise(px / 3., py / 14., 8) * 0.3;
                            *c = mix(*c, bark.map(|v| v * (0.85 - 0.45 * side + grainy)), k);
                        }
                    }
                }
            }
            for (lx, ly, r, id) in &leaves {
                if ly + r * 1.6 < top || ly - r * 1.6 > bottom {
                    continue;
                }
                let (s, k) = (hash(*id, 7, 3) * PI).sin_cos();
                let light = 0.6 + 0.75 * hash(*id, 9, 3);
                let from = (lx - r * 1.6).max(0.) as usize;
                let to = ((lx + r * 1.6).max(0.) as usize).min(w - 1);
                for (j, row) in part.chunks_mut(w).enumerate() {
                    let y = top + j as f32 + 0.5;
                    for (x, c) in row.iter_mut().enumerate().take(to + 1).skip(from) {
                        let (dx, dy) = (x as f32 + 0.5 - lx, y - ly);
                        let (u, v) = ((dx * k + dy * s) / (r * 1.5), (dy * k - dx * s) / (r * 0.8));
                        let a = ((1. - u.hypot(v)) * r + 0.5).clamp(0., 1.);
                        if a > 0. {
                            let warm = 0.1 * (hash(*id, 11, 3) - 0.5);
                            let leaf = [green[0] + warm, green[1] + warm * 0.4, green[2]];
                            *c = mix(*c, leaf.map(|v| v * light), a * 0.94);
                        }
                    }
                }
            }
        });
    out
}

fn frame(pic: &Pic, cx: &Cx) -> Pic {
    let p = &cx.p;
    let (w, h) = (pic.w as f32, pic.h as f32);
    let wide = cx.len("width").min(w.min(h) * 0.45);
    let color = p.color("color");
    let kind = p.choice("kind").to_owned();
    let u = cx.u.max(0.3);
    // The bevel of a moulding: bright on the side of the light.
    let moulding = |t: f32, horizontal: bool, near: bool| {
        let bump = (t * PI).sin() * 0.35 + (t * PI * 3.).sin() * 0.12;
        let lit = match (horizontal, near) {
            (true, true) => 0.18,
            (false, true) => 0.08,
            (true, false) => -0.14,
            (false, false) => -0.06,
        };
        0.72 + bump + lit * (1. - 2. * t)
    };
    pic.map(|x, y, c| {
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        let (dx, dy) = (fx.min(w - fx), fy.min(h - fy));
        let d = dx.min(dy);
        let horizontal = dy < dx;
        let near = if horizontal {
            fy < h * 0.5
        } else {
            fx < w * 0.5
        };
        let cover = |edge: f32, at: f32| (edge - at + 0.5).clamp(0., 1.);
        match kind.as_str() {
            "line" => {
                let line = (3. * u).max(1.);
                mix(c, color, cover(wide + line, d) * (1. - cover(wide, d)))
            }
            "double" => {
                let line = (3. * u).max(1.);
                let one = cover(wide + line, d) * (1. - cover(wide, d));
                let at = wide * 0.72;
                let two = cover(at + line * 0.5, d) * (1. - cover(at - line * 0.5, d));
                mix(c, color, one.max(two))
            }
            "mat" => {
                let outer = wide * 0.28;
                if d < outer {
                    let s = moulding(d / outer, horizontal, near);
                    return [0.1, 0.09, 0.085].map(|v| v * s * 1.5);
                }
                let k = cover(wide, d);
                let bevel = cover(wide, d) * (1. - cover(wide - 4. * u, d));
                let shade = 1. - 0.28 * smooth(outer + 10. * u, outer, d);
                let paper = color.map(|v| v * shade);
                mix(mix(c, paper, k), [if near { 0.78 } else { 1. }; 3], bevel)
            }
            "wood" | "gold" => {
                if d >= wide {
                    let shadow = 0.5 * smooth(wide + 14. * u, wide, d) * f32::from(near);
                    return c.map(|v| v * (1. - shadow));
                }
                let (along, across) = if horizontal { (fx, d) } else { (fy, d) };
                let s = moulding(d / wide, horizontal, near);
                // A thin shadow where the corners meet.
                let joint = 1. - 0.45 * (1. - ((dx - dy).abs() / (1.6 * u)).min(1.));
                if kind == "gold" {
                    let n = clouds(along / (90. * u), across / (90. * u), 5, 4) * 0.3 + 0.8;
                    let ridge = 1. + 0.12 * (across / wide * PI * 9.).sin();
                    [0.95, 0.74, 0.34].map(|v| v * s * n * ridge * joint)
                } else {
                    let ring = noise(along / (140. * u), across / (5. * u), 4);
                    let fine = noise(along / (60. * u), across / (1.4 * u), 9);
                    let n = 0.62 + 0.4 * ring + 0.16 * fine;
                    [0.5, 0.31, 0.17].map(|v| v * s * n * 1.35 * joint)
                }
            }
            "film" => {
                // Perforations run along the long sides.
                let wide_photo = w >= h;
                let (edge, along) = if wide_photo { (dy, fx) } else { (dx, fy) };
                if edge >= wide {
                    let end = if wide_photo { dx } else { dy };
                    return mix(c, [0.03; 3], cover(wide * 0.2, end));
                }
                let pitch = wide * 0.62;
                let (a, b) = (
                    ((along / pitch).fract() - 0.5).abs() * pitch,
                    (edge - wide * 0.45).abs(),
                );
                let (hx, hy) = (pitch * 0.27, wide * 0.2);
                let r = pitch * 0.09;
                let q = (a - hx + r).max(0.).hypot((b - hy + r).max(0.)) - r;
                mix([0.03; 3], [0.93; 3], (0.5 - q).clamp(0., 1.))
            }
            "instant" => {
                let bottom = h - fy;
                let side = wide * 0.45;
                let k = cover(side, dx)
                    .max(cover(side, fy))
                    .max(cover(wide * 1.6, bottom));
                let paper = 0.955 + 0.02 * (hash(x as i32, y as i32, 3) - 0.5);
                let inner = smooth(
                    5. * u,
                    0.,
                    (dx - side).min(fy - side).min(bottom - wide * 1.6).abs(),
                );
                mix(c, color.map(|v| v * paper), k).map(|v| v * (1. - 0.1 * inner))
            }
            "rough" => {
                let n = clouds(fx / (46. * u), fy / (46. * u), 12, 5);
                let brush = noise(
                    if horizontal { fx } else { fy } / (150. * u),
                    d / (5. * u),
                    6,
                );
                let at = d + (n - 0.5) * wide * 1.3 + (brush - 0.5) * wide * 0.7;
                mix(c, color, 1. - smooth(wide * 0.62, wide * 0.72, at))
            }
            "round" => {
                let q = ((wide - dx).max(0.)).hypot((wide - dy).max(0.));
                mix(c, color, (q - wide + 0.5).clamp(0., 1.))
            }
            _ => mix(c, color, cover(wide, d)),
        }
    })
}
