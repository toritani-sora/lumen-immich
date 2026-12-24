//! Looks made from edges, and surface textures.
use super::{Cx, distort::weave, tools::*};
use rayon::prelude::*;

pub(super) fn run(id: &str, pic: &Pic, cx: &Cx) -> Option<Pic> {
    let p = &cx.p;
    let u = cx.u;
    let (w, h) = (pic.w as f32, pic.h as f32);
    Some(match id {
        "emboss" => {
            let (dx, dy) = direction(p.n("angle"));
            let (d, k) = (cx.len("height") * 0.5, p.pc("amount"));
            pic.make(|x, y| {
                let a = pic.at(x + dx * d, y + dy * d);
                let b = pic.at(x - dx * d, y - dy * d);
                std::array::from_fn(|i| 0.5 + (b[i] - a[i]) * k)
            })
        }
        "find-edges" => {
            let r = cx.len("radius");
            let k = p.pc("amount") * 3.;
            let soft = pic.blur(r);
            pic.map(|x, y, _| {
                let (x, y) = (x as isize, y as isize);
                let (l, m) = (soft.get(x - 1, y), soft.get(x + 1, y));
                let (t, b) = (soft.get(x, y - 1), soft.get(x, y + 1));
                std::array::from_fn(|i| {
                    1. - ((m[i] - l[i]).hypot(b[i] - t[i]) * k * (0.6 + r)).min(1.)
                })
            })
        }
        "contour" => {
            let t = p.n("level") / 255.;
            let soft = pic.blur(1.2 * u);
            pic.map(|x, y, _| {
                let (x, y) = (x as isize, y as isize);
                let c = soft.get(x, y);
                let n = [
                    soft.get(x + 1, y),
                    soft.get(x, y + 1),
                    soft.get(x - 1, y),
                    soft.get(x, y - 1),
                ];
                std::array::from_fn(|i| f32::from(!(c[i] >= t && n.iter().any(|v| v[i] < t))))
            })
        }
        "glow-edges" => {
            let soft = pic.blur(p.n("smooth") * 0.5 * u);
            let edges = Pic {
                px: channel_edges(&soft),
                ..*pic
            };
            let width = p.n("width") * u;
            let e = if width > 1.2 {
                maximum(&edges, width * 0.5, true, false)
            } else {
                edges
            };
            let k = p.n("bright") * 0.9;
            pic.map(|x, y, c| {
                let v = e.px[y * pic.w + x];
                std::array::from_fn(|i| v[i] * k * (0.4 + 0.6 * c[i]))
            })
        }
        "oil" => {
            let r = cx.len("size").max(1.);
            let style = p.pc("style");
            let base = paint(pic, r, 0.8);
            let dir = flow(pic, r * 2.);
            let at = |x: usize, y: usize| {
                let d = dir[y * pic.w + x];
                (d[0], d[1])
            };
            let out = streak(&base, r * style * 1.4, at);
            let shine = p.pc("shine");
            if shine <= 0. {
                return Some(out);
            }
            // The ridges that bristles leave, along the strokes.
            let mut noise_map = pic.clone();
            noise_map.px.par_iter_mut().enumerate().for_each(|(i, c)| {
                let (x, y) = ((i % pic.w) as f32, (i / pic.w) as f32);
                *c = [grain(x, y, (1.6 * u).max(1.), 31, true) * 0.3; 3];
            });
            let ridges = streak(&noise_map, (r * 1.8).max(3.), at).gray();
            let bumps = Map {
                v: ridges
                    .v
                    .iter()
                    .zip(out.gray().v)
                    .map(|(a, b)| a + b * 0.35)
                    .collect(),
                ..ridges
            };
            let light = bumps.relief(p.n("angle"), 9.);
            out.map(|x, y, c| {
                let l = light.v[y * pic.w + x] * shine * 0.42;
                c.map(|v| v + l * (0.25 + v * 0.6))
            })
        }
        "solarize" => {
            let t = p.n("level") / 255.;
            pic.map(|_, _, c| {
                c.map(|v| {
                    if v > t {
                        (1. - v) * t / (1. - t).max(1e-3)
                    } else {
                        v
                    }
                })
            })
        }
        "diffuse" => {
            let r = cx.len("amount");
            let mode = p.choice("mode").to_owned();
            pic.map(|x, y, c| {
                let (i, j) = (x as i32, y as i32);
                let v = pic.at(
                    x as f32 + 0.5 + (hash(i, j, 1) * 2. - 1.) * r,
                    y as f32 + 0.5 + (hash(i, j, 2) * 2. - 1.) * r,
                );
                match mode.as_str() {
                    "darken" if luma(v) > luma(c) => c,
                    "lighten" if luma(v) < luma(c) => c,
                    _ => v,
                }
            })
        }
        "tiles" => {
            let size = w.min(h) / p.n("count");
            let (k, seed) = (p.pc("offset") * size, p.seed());
            let gap = p.color("color");
            pic.make(|x, y| {
                let (i, j) = ((x / size).floor() as i32, (y / size).floor() as i32);
                // Later tiles lie on top; look for the last one covering this point.
                for b in (j - 1..=j + 1).rev() {
                    for a in (i - 1..=i + 1).rev() {
                        let dx = (hash(a, b, seed) - 0.5) * 2. * k;
                        let dy = (hash(a, b, seed + 1) - 0.5) * 2. * k;
                        let (u, v) = (x - dx, y - dy);
                        if (u / size).floor() as i32 == a && (v / size).floor() as i32 == b {
                            return pic.at(u, v);
                        }
                    }
                }
                gap
            })
        }
        "wind" => {
            let long = cx.len("length");
            let from = if p.choice("dir") == "right" { 1. } else { -1. };
            let method = p.choice("method").to_owned();
            let n = (long.ceil() as i32).clamp(2, 160);
            pic.make(|x, y| {
                let row = (y / u.max(1.)) as i32;
                let power = match method.as_str() {
                    "blast" => 0.6 + 0.8 * hash(row, 3, 8),
                    "stagger" => 1.3 * hash(row, 3, 8).powi(2),
                    _ => 0.15 + 0.8 * hash(row, 3, 8).powi(2),
                };
                let x = if method == "stagger" {
                    x + (hash(row, 5, 8) - 0.5) * long * 0.3
                } else {
                    x
                };
                let own = pic.at(x, y);
                let mut out = own;
                let mut best = luma(own);
                // Bright spots upwind leave a fading trail.
                for i in 1..n {
                    let t = i as f32 / n as f32;
                    let c = pic.at(x + from * t * long * power, y);
                    let l = luma(c) - t * 0.75;
                    if l > best {
                        best = l;
                        out = mix(own, c, 1. - t);
                    }
                }
                out
            })
        }
        "extrude" => {
            let size = cx.len("size").max(3.);
            let depth = cx.len("depth") / (w.max(h) * 0.5);
            let (pyramid, level) = (p.choice("kind") == "pyramid", p.flag("level"));
            let soft = pic.blur(size * 0.3);
            let (x0, y0) = (w * 0.5, h * 0.5);
            let tall = |i: i32, j: i32| {
                let k = if level {
                    luma(soft.at((i as f32 + 0.5) * size, (j as f32 + 0.5) * size)).clamp(0., 1.)
                } else {
                    hash(i, j, 77)
                };
                1. + depth * k * 2.
            };
            pic.make(|x, y| {
                let (dx, dy) = (x - x0, y - y0);
                // Walk from the farthest height down along the line of sight.
                let steps = 28;
                let top = 1. + depth * 2.;
                for s in 0..=steps {
                    let z = lerp(top, 1., s as f32 / steps as f32);
                    let (u, v) = (x0 + dx / z, y0 + dy / z);
                    let (i, j) = ((u / size).floor() as i32, (v / size).floor() as i32);
                    let t = tall(i, j);
                    let (fu, fv) = ((u / size).fract().abs(), (v / size).fract().abs());
                    let roof = if pyramid {
                        1. + (t - 1.) * (1. - 2. * (fu - 0.5).abs().max((fv - 0.5).abs()))
                    } else {
                        t
                    };
                    if roof + 1e-4 < z {
                        continue;
                    }
                    let c = if pyramid || t - z > (top - 1.) / steps as f32 * 1.5 {
                        soft.at((i as f32 + 0.5) * size, (j as f32 + 0.5) * size)
                    } else {
                        return pic.at(u, v);
                    };
                    let (ax, ay) = (fu - 0.5, fv - 0.5);
                    let shade = if ax.abs() > ay.abs() {
                        if ax > 0. { 0.55 } else { 0.95 }
                    } else if ay > 0. {
                        0.42
                    } else {
                        1.12
                    };
                    return c.map(|v| v * shade);
                }
                pic.at(x, y)
            })
        }

        "craquelure" => {
            let size = cx.len("spacing").max(3.) * 2.;
            let (depth, bright) = (p.n("depth") / 10., p.n("bright") / 10.);
            let crack = pic.gray().make(|x, y| {
                let n = (clouds(x / size * 1.5, y / size * 1.5, 4, 3) - 0.5) * size * 0.8;
                let c = cell(x + n, y - n, size, 21);
                smooth(0., 2.6 * u + size * 0.05, c.gap)
            });
            let light = crack.blur(0.8 * u).relief(120., 3. / u.max(0.4) * u);
            pic.map(|x, y, c| {
                let i = y * pic.w + x;
                let groove = lerp(lerp(1., bright * 0.8, depth), 1., crack.v[i]);
                let l = light.v[i] * 0.3 * depth;
                c.map(|v| v * groove + l * (0.3 + 0.7 * v))
            })
        }
        "grain" => {
            let (k, contrast) = (p.pc("amount"), p.pc("contrast"));
            let kind = p.choice("kind").to_owned();
            let s = (1.2 * u).max(1.);
            pic.map(|x, y, c| {
                let (x, y) = (x as f32, y as f32);
                let n = match kind.as_str() {
                    "soft" => grain(x, y, s * 1.6, 3, true) * 0.5,
                    "sprinkles" => {
                        let c = cell(x, y, s * 6., 9);
                        if hash(c.id.0, c.id.1, 5) < k {
                            2.4 * smooth(s * 1.6, 0., c.near)
                        } else {
                            0.
                        }
                    }
                    "clumped" => {
                        (clouds(x / (s * 5.), y / (s * 5.), 7, 2) - 0.5)
                            * 5.
                            * (0.4 + 0.6 * grain(x, y, s, 3, false).abs())
                    }
                    "enlarged" => grain(x, y, s * 3.4, 3, true),
                    "stippled" => {
                        let l = luma(c).clamp(0., 1.);
                        if hash((x / s) as i32, (y / s) as i32, 3) > l {
                            -2.2
                        } else {
                            1.2
                        }
                    }
                    "horizontal" => (noise(x / (s * 60.), y / s, 4) - 0.5) * 3.6,
                    "vertical" => (noise(x / s, y / (s * 60.), 4) - 0.5) * 3.6,
                    "speckle" => {
                        let n = grain(x, y, s * 2., 3, true);
                        if n > 1.4 {
                            2.6
                        } else if n < -1.4 {
                            -2.6
                        } else {
                            0.
                        }
                    }
                    _ => grain(x, y, s, 3, true),
                };
                let g = 0.6 + contrast * 0.9;
                c.map(|v| (v - 0.5) * g.max(1.) + 0.5 + n * k * 0.3)
            })
        }
        "mosaic-tiles" => {
            let size = cx.len("size").max(3.) * 1.6;
            let (grout, bright) = (cx.len("grout"), p.n("bright") / 10.);
            let gap = pic.gray().make(|x, y| {
                let n = |s| (noise(x / size * 1.3, y / size * 1.3, s) - 0.5) * size * 0.35;
                let (a, b) = ((x + n(1)) / size, (y + n(2)) / size);
                let d = (0.5 - (a.fract() - 0.5).abs()).min(0.5 - (b.fract() - 0.5).abs()) * size;
                smooth(grout * 0.35, grout * 0.35 + 1.4 * u + 0.6, d)
            });
            let light = gap.blur(1.4 * u).relief(130., 4.);
            pic.map(|x, y, c| {
                let i = y * pic.w + x;
                let g = gap.v[i];
                c.map(|v| v * lerp(bright * 0.75, 1., g) + light.v[i] * 0.16)
            })
        }
        "patchwork" => {
            let size = cx.len("size").max(3.) * 1.6;
            let k = p.n("relief") / 25.;
            let soft = pic.blur(size * 0.3);
            pic.make(|x, y| {
                let (i, j) = ((x / size).floor(), (y / size).floor());
                let c = soft.at((i + 0.5) * size, (j + 0.5) * size);
                // Squares stand higher where the photo is brighter.
                let rise = luma(c) * k;
                let (a, b) = (x - i * size, y - j * size);
                let line = (size * 0.12).max(1.);
                let lit = 1. - smooth(0., line, a.min(b));
                let dark = 1. - smooth(0., line, (size - a).min(size - b));
                let weave = (weave(a / (2.2 * u).max(1.), b / (2.2 * u).max(1.)) - 0.5) * 0.08 * k;
                c.map(|v| v * (1. - 0.7 * dark * (0.3 + rise)) + 0.35 * lit * rise + weave)
            })
        }
        "stained-glass" => {
            let size = cx.len("size").max(3.) * 1.4;
            let (border, light) = (cx.len("border"), p.n("light") / 10.);
            let line = p.color("color");
            let soft = pic.blur(size * 0.25);
            let half = w.hypot(h) * 0.5;
            pic.make(|x, y| {
                let c = cell(x, y, size, 17);
                let glow = 1. + light * (1. - (x - w * 0.5).hypot(y - h * 0.5) / half) * 0.9;
                let v = soft
                    .at(c.x, c.y)
                    .map(|v| v * glow * (0.92 + 0.16 * hash(c.id.0, c.id.1, 2)));
                mix(
                    line,
                    v,
                    smooth(border * 0.5 - 0.6, border * 0.5 + 0.8, c.gap),
                )
            })
        }
        "texturizer" => {
            let k = p.n("relief") / 50.;
            let tex = texture(pic, p.choice("kind"), p.pc("scale") * u);
            let light = tex.relief(p.n("angle"), 5.);
            pic.map(|x, y, c| {
                let l = light.v[y * pic.w + x] * k * 0.9;
                c.map(|v| v + l * (0.35 + 0.65 * v))
            })
        }
        _ => return None,
    })
}

pub(super) fn channel_edges(p: &Pic) -> Vec<Px> {
    p.map(|x, y, _| {
        let (x, y) = (x as isize, y as isize);
        let (l, r) = (p.get(x - 1, y), p.get(x + 1, y));
        let (t, b) = (p.get(x, y - 1), p.get(x, y + 1));
        std::array::from_fn(|i| ((r[i] - l[i]).hypot(b[i] - t[i]) * 0.9).min(1.))
    })
    .px
}

/// The surface of a material, 0..1.
pub(super) fn texture(pic: &Pic, kind: &str, scale: f32) -> Map {
    let s = scale.max(0.12);
    pic.gray()
        .make(|x, y| match kind {
            "burlap" => {
                let n = (noise(x / (30. * s), y / (30. * s), 6) - 0.5) * 6. * s;
                weave((x + n) / (15. * s), (y - n) / (15. * s))
                    * (0.7 + 0.3 * noise(x / (3. * s), y / (3. * s), 8))
            }
            "brick" => {
                let row = (y / (34. * s)).floor();
                let u = x / (84. * s) + if row as i32 % 2 == 0 { 0.5 } else { 0. };
                let (a, b) = (
                    (0.5 - (u.fract() - 0.5).abs()) * 84.,
                    (0.5 - ((y / (34. * s)).fract() - 0.5).abs()) * 34.,
                );
                smooth(1., 5., a.min(b))
                    * (0.75 + 0.25 * clouds(x / (12. * s), y / (12. * s), 3, 3))
            }
            "sandstone" => clouds(x / (9. * s), y / (9. * s), 2, 4) * 1.5,
            "paper" => {
                let long = clouds(x / (60. * s), y / (6. * s), 5, 3);
                let cross = clouds(x / (6. * s), y / (60. * s), 15, 3);
                0.5 * long + 0.5 * cross + 0.3 * clouds(x / (10. * s), y / (10. * s), 9, 3)
            }
            _ => weave(x / (8. * s), y / (8. * s)),
        })
        .blur(0.5 * s)
}
