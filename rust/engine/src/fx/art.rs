//! Paintings and drawings after the photo: art materials and brush strokes.
use super::{Cx, stylize::texture, tools::*};
use rayon::prelude::*;

/// Strokes along one direction: light and dark as fine lines, -1..1.
pub(super) fn hatch(pic: &Pic, dir: (f32, f32), long: f32, thick: f32, seed: u32) -> Map {
    let (dx, dy) = dir;
    let (long, thick) = (long.max(2.), thick.max(0.8));
    pic.gray().make(|x, y| {
        let (a, b) = (x * dx + y * dy, x * dy - y * dx);
        let bend = (noise(a / (long * 3.), b / (long * 3.), seed + 5) - 0.5) * thick * 4.;
        let n = noise(a / long, (b + bend) / thick, seed) * 0.65
            + noise(a / (long * 0.4), (b + bend) / (thick * 0.6), seed + 1) * 0.35;
        (n - 0.5) * 2.6
    })
}
fn sharpen(p: &Pic, sigma: f32, k: f32) -> Pic {
    if k <= 0. {
        return p.clone();
    }
    let soft = p.blur(sigma);
    p.map(|x, y, c| {
        let b = soft.px[y * p.w + x];
        std::array::from_fn(|i| c[i] + (c[i] - b[i]) * k)
    })
}
fn steps(v: f32, n: f32) -> f32 {
    (v.clamp(0., 1.) * n).round() / n
}

pub(super) fn run(id: &str, pic: &Pic, cx: &Cx) -> Option<Pic> {
    let p = &cx.p;
    let u = cx.u;
    let i = |x: usize, y: usize| y * pic.w + x;
    let down = (0.707f32, 0.707f32);
    let up = (0.707f32, -0.707f32);
    Some(match id {
        "colored-pencil" => {
            let wide = p.n("width") * u;
            let press = p.n("pressure") / 15.;
            let paper = p.n("paper") / 50.;
            let a = hatch(pic, up, 34. * u, wide * 0.8, 3);
            let b = hatch(pic, down, 34. * u, wide * 0.8, 9);
            let edge = pic.gray().edges(1.4 * u);
            let soft = pic.blur(1.2 * u);
            pic.map(|x, y, _| {
                let n = i(x, y);
                let c = soft.px[n];
                let l = luma(c);
                // Darker places are covered by both directions.
                let ink = (1. - l) * 1.25 + edge.v[n] * 0.9 - 0.45 + press * 0.55;
                let k = smooth(-0.35, 0.55, ink + a.v[n] * 0.45).max(smooth(
                    0.1,
                    0.9,
                    ink + b.v[n] * 0.4,
                ));
                mix([paper * 0.92 + 0.06; 3], c.map(|v| v * 0.94), k)
            })
        }
        "cutout" => {
            let n = p.n("levels");
            let simple = p.n("simple");
            let base = paint(
                pic,
                (2. + simple * 2.2) * u * (4. - p.n("fidelity")) * 0.7,
                1.,
            );
            let base = paint(&base, (2. + simple * 1.6) * u, 1.);
            base.map(|_, _, c| {
                let v = to_hsl(unit(c));
                from_hsl([
                    (v[0] / 12.).round() * 12.,
                    steps(v[1], n + 1.),
                    steps(v[2], n),
                ])
            })
        }
        "dry-brush" | "watercolor" | "fresco" | "paint-daubs" | "palette-knife" => {
            let (radius, sharp) = match id {
                "watercolor" => ((16. - p.n("detail")) * 0.9, 0.6),
                "paint-daubs" => (p.n("size") * 0.8, 0.8),
                "palette-knife" => (p.n("size") * (4. - p.n("detail")) * 0.5, 1.),
                _ => (1.5 + p.n("size") * 1.1 + (10. - p.n("detail")) * 0.3, 0.8),
            };
            let base = paint(pic, (radius * u).max(1.), sharp);
            match id {
                "watercolor" => {
                    let (dark, tex) = (p.n("shadow") / 10., p.n("texture") / 3.);
                    let edge = base.gray().edges(1.4 * u).blur(0.6 * u);
                    let wash = pic
                        .gray()
                        .make(|x, y| clouds(x / (90. * u), y / (90. * u), 4, 5) - 0.5);
                    base.map(|x, y, c| {
                        let n = i(x, y);
                        let l = luma(c);
                        // Pigment gathers at the edge of each wash.
                        let k = 1. - 0.5 * edge.v[n] - dark * 0.7 * (1. - smooth(0., 0.7, l))
                            + wash.v[n] * 0.5 * tex;
                        let grainy = (hash(x as i32 / 2, y as i32 / 2, 4) - 0.5) * 0.05 * tex;
                        c.map(|v| 1. - (1. - v * k.max(0.)) * 0.94 + grainy)
                    })
                }
                "paint-daubs" => {
                    let kind = p.choice("kind").to_owned();
                    let rough = pic
                        .gray()
                        .make(|x, y| clouds(x / (12. * u), y / (12. * u), 3, 3) - 0.5);
                    let out = sharpen(&base, 2. * u, p.n("sharp") / 12.);
                    out.map(|x, y, c| {
                        let n = rough.v[i(x, y)];
                        match kind.as_str() {
                            "rough" => c.map(|v| v + n * 0.35 + 0.05),
                            "dark" => c.map(|v| v * (0.86 + n * 0.7)),
                            "sparkle" => {
                                c.map(|v| (0.5 - ((v * 3.).fract() - 0.5).abs()) * 0.5 + v * 0.75)
                            }
                            _ => c,
                        }
                    })
                }
                "palette-knife" => {
                    let light = base
                        .gray()
                        .blur((0.5 + p.n("soft") * 0.4) * u)
                        .relief(120., 3.);
                    base.map(|x, y, c| {
                        let l = light.v[i(x, y)] * 0.12;
                        c.map(|v| v + l)
                    })
                }
                "fresco" => {
                    let k = p.n("texture") / 3.;
                    let edge = pic.gray().edges(1.6 * u);
                    base.map(|x, y, c| {
                        let l = luma(c);
                        let n = (clouds(x as f32 / (14. * u), y as f32 / (14. * u), 6, 3) - 0.5)
                            * 0.4
                            * k;
                        let g = 0.82 + 0.5 * smooth(0.1, 0.9, l) - edge.v[i(x, y)] * 0.7 + n;
                        colour3(c.map(|v| (v * g - 0.02).max(0.)), 1.12)
                    })
                }
                _ => {
                    let k = p.n("texture") / 3.;
                    base.map(|x, y, c| {
                        let n =
                            (noise(x as f32 / (5. * u).max(1.), y as f32 / (2. * u).max(1.), 6)
                                - 0.5)
                                * 0.16
                                * k;
                        c.map(|v| v + n)
                    })
                }
            }
        }
        "film-grain" => {
            let (g, area, power) = (
                p.n("grain") / 20.,
                p.n("area") / 20.,
                p.n("intensity") / 10.,
            );
            pic.map(|x, y, c| {
                let l = luma(c).clamp(0., 1.);
                let n = grain(x as f32, y as f32, (1.4 * u).max(1.), 5, true)
                    * 0.28
                    * g
                    * (1. - l * 0.6);
                let lift = smooth(1. - area * 0.8 - 0.05, 1.05, l) * power * 0.5;
                c.map(|v| v + n + lift * (1. - v))
            })
        }
        "neon" => {
            let size = p.n("size");
            let edge = pic.gray().edges((1. + size.abs() * 0.12) * u);
            let halo = edge.blur((2. + size.abs() * 1.2) * u);
            let (k, color) = (p.n("bright") / 16., p.color("color"));
            pic.map(|x, y, c| {
                let n = i(x, y);
                let l = luma(c).clamp(0., 1.);
                let glow = edge.v[n] * 0.8 + halo.v[n] * 1.6;
                let glow = if size < 0. {
                    (0.8 - glow).max(0.)
                } else {
                    glow
                };
                let base = [l * 0.32; 3];
                std::array::from_fn(|q| base[q] + (color[q] * 0.9 + 0.1 * glow) * glow * k)
            })
        }
        "plastic-wrap" => {
            let (k, detail) = (p.n("strength") / 20., p.n("detail"));
            let smooth_by = p.n("smooth") * 0.45 * u;
            let g = pic.gray().blur((16. - detail) * 0.35 * u + smooth_by);
            let folds = Map {
                v: (0..g.v.len())
                    .into_par_iter()
                    .map(|n| {
                        let (x, y) = ((n % pic.w) as f32, (n / pic.w) as f32);
                        g.v[n] * 0.8 + (clouds(x / (90. * u), y / (90. * u), 5, 3) - 0.5) * 0.7
                    })
                    .collect(),
                ..g
            };
            let r = folds.relief(115., 45. * u);
            pic.map(|x, y, c| {
                let v = r.v[i(x, y)];
                let shine = smooth(0.2, 0.75, v).powi(2) * k;
                let dark = smooth(0.2, 0.9, -v) * k * 0.45;
                c.map(|c| c * (1. - dark) + shine * 0.85 * (1. - c * 0.6))
            })
        }
        "poster-edges" => {
            let n = p.n("levels") + 2.;
            let base = paint(pic, 2. * u.max(0.6), 0.8);
            let wide = p.n("width") * 0.5 * u;
            let edge = base.gray().edges((0.8 + wide).max(0.8));
            let k = 0.5 + p.n("power") * 0.35;
            base.map(|x, y, c| {
                let e = smooth(0.12, 0.45, edge.v[i(x, y)] * k);
                let l = luma(c);
                with_luma(c, steps(l, n * 2.)).map(|v| v * (1. - e))
            })
        }
        "rough-pastels" => {
            let long = (4. + p.n("length")) * u;
            let base = streak(
                &paint(pic, (22. - p.n("detail")) * 0.35 * u, 0.6),
                long * 0.5,
                |_, _| up,
            );
            let lines = hatch(pic, up, long * 1.6, 2.2 * u, 4);
            let tex = texture(pic, "canvas", u).relief(120., 4.);
            let k = p.n("relief") / 50.;
            base.map(|x, y, c| {
                let n = i(x, y);
                let l = lines.v[n] * 0.16 + tex.v[n] * 0.4 * k;
                colour3(c.map(|v| v + l * (0.4 + 0.6 * v)), 1.1)
            })
        }
        "smudge-stick" => {
            let long = (2. + p.n("length") * 2.5) * u;
            let base = streak(&pic.blur(0.8 * u), long, |_, _| up);
            let n0 = hatch(pic, up, long * 2., 2. * u, 7);
            let (area, k) = (p.n("area") / 20., p.n("intensity") / 10.);
            base.map(|x, y, c| {
                let l = luma(c).clamp(0., 1.);
                let light = smooth(0.95 - area * 0.8, 1.05, l) * k * 0.45;
                let dark = (1. - smooth(0., 0.45, l)) * 0.25 * k;
                let n = n0.v[i(x, y)] * 0.09;
                c.map(|v| v * (1. - dark) + light * (1. - v) + n)
            })
        }
        "sponge" => {
            let size = (6. + p.n("size") * 3.5) * u;
            let k = p.n("contrast") / 25.;
            let base = paint(pic, (1. + p.n("smooth") * 0.7) * u, 0.7);
            base.map(|x, y, c| {
                let (x, y) = (x as f32, y as f32);
                let n = clouds(x / size, y / size, 8, 3);
                let hole = smooth(0.4, 0.62, n);
                let g = lerp(1. - 0.4 * k, 1. + 0.12 * k, hole);
                colour3(c.map(|v| v * g), 1. + 0.2 * k)
            })
        }
        "underpaint" => {
            let size = (3. + p.n("size") * 0.9) * u;
            let base = paint(&pic.blur(size * 0.4), size, 0.9);
            let edge = pic.gray().edges(3. * u);
            let tex = texture(pic, "canvas", u).relief(120., 4.);
            let (cover, k) = (p.n("texture") / 40., p.n("relief") / 50.);
            base.map(|x, y, c| {
                let n = i(x, y);
                let t = tex.v[n] * k * 0.6 * (cover + (1. - cover) * (1. - edge.v[n]) * 0.6);
                c.map(|v| v + t * (0.4 + v * 0.6))
            })
        }

        "accented-edges" => {
            let soft = pic.blur(p.n("smooth") * 0.4 * u);
            let edge = soft.gray().edges((p.n("width") * 0.5 * u).max(0.8));
            let k = (p.n("bright") - 25.) / 25.;
            pic.map(|x, y, _| {
                let n = i(x, y);
                let e = smooth(0.06, 0.5, edge.v[n]) * k.abs();
                mix(soft.px[n], [if k > 0. { 1. } else { 0. }; 3], e)
            })
        }
        "angled-strokes" | "crosshatch" | "dark-strokes" => {
            let long = match id {
                "dark-strokes" => 7.,
                _ => p.n("length"),
            } * u;
            let a = streak(pic, long, |_, _| up);
            let b = streak(pic, long, |_, _| down);
            let out = match id {
                "angled-strokes" => {
                    let t = p.pc("balance");
                    pic.map(|x, y, c| {
                        // Light areas run one way, dark areas the other.
                        let k = smooth(t - 0.15, t + 0.15, luma(c));
                        mix(b.px[i(x, y)], a.px[i(x, y)], k)
                    })
                }
                "crosshatch" => {
                    let (h1, h2) = (
                        hatch(pic, up, long * 2., 1.6 * u, 3),
                        hatch(pic, down, long * 2., 1.6 * u, 8),
                    );
                    let k = p.n("strength") * 0.07;
                    pic.map(|x, y, _| {
                        let n = i(x, y);
                        let l = (h1.v[n] + h2.v[n]) * k;
                        let c = mix(a.px[n], b.px[n], 0.5);
                        c.map(|v| v + l * (0.3 + v))
                    })
                }
                _ => {
                    let t = p.n("balance") / 10.;
                    let (black, white) = (p.n("black") / 10., p.n("white") / 10.);
                    pic.map(|x, y, c| {
                        let n = i(x, y);
                        let l = luma(c);
                        let v = mix(b.px[n], a.px[n], smooth(t - 0.2, t + 0.2, l));
                        let dark = (1. - smooth(0., 0.55, l)) * black;
                        let light = smooth(0.55, 1., l) * white;
                        v.map(|v| v * (1. - dark * 0.85) + light * (1. - v) * 0.8)
                    })
                }
            };
            let k = if id == "dark-strokes" {
                0.4
            } else {
                p.n("sharp") * 0.25
            };
            sharpen(&out, 1.4 * u, k)
        }
        "ink-outlines" => {
            let base = streak(pic, p.n("length") * u, |_, _| up);
            let edge = pic.gray().edges(1.2 * u);
            let (dark, light) = (p.n("dark") / 50., p.n("light") / 50.);
            base.map(|x, y, c| {
                let e = smooth(0.05, 0.28, edge.v[i(x, y)]);
                let l = luma(c);
                let v = c.map(|v| v * (1. - dark * 0.7 * (1. - l)) + light * 0.5 * l * (1. - v));
                v.map(|v| v * (1. - 0.9 * e))
            })
        }
        "spatter" | "sprayed" => {
            let r = p.n("radius") * u;
            let dir = if id == "sprayed" {
                stroke_dir(p.choice("dir"))
            } else {
                (0., 0.)
            };
            let long = if id == "sprayed" {
                p.n("length") * u
            } else {
                0.
            };
            let s = if id == "spatter" {
                p.n("smooth") * 0.9 * u
            } else {
                1.6 * u
            }
            .max(1.);
            pic.make(|x, y| {
                let n = |k| {
                    (noise(x / s, y / s, k) + noise(x / (s * 0.45), y / (s * 0.45), k + 7) - 1.) * r
                };
                let along = (noise(
                    (x * dir.1 - y * dir.0) / (1.6 * u).max(1.),
                    (x + y) / (30. * u),
                    3,
                ) - 0.5)
                    * 2.
                    * long;
                pic.at(x + n(1) + dir.0 * along, y + n(2) + dir.1 * along)
            })
        }
        "sumi" => {
            let wide = p.n("width") * u;
            let press = p.n("pressure") / 15.;
            let contrast = 1. + p.n("contrast") / 14.;
            let soft = streak(&pic.blur(wide * 0.25), wide, |_, _| up);
            let lines = hatch(pic, up, wide * 6., wide * 0.35, 6);
            let edge = pic.gray().edges(wide * 0.3).blur(wide * 0.15);
            soft.map(|x, y, c| {
                let n = i(x, y);
                let l = luma(c);
                let ink = smooth(0.75, 0.05, l + lines.v[n] * 0.12) * (0.5 + press)
                    + edge.v[n] * (0.6 + press);
                let v = c.map(|v| (v - 0.5) * contrast + 0.58);
                v.map(|v| v * (1. - ink.clamp(0., 1.)))
            })
        }
        _ => return None,
    })
}

pub(super) fn stroke_dir(id: &str) -> (f32, f32) {
    match id {
        "h" => (1., 0.),
        "v" => (0., 1.),
        "left" => (0.707, 0.707),
        _ => (0.707, -0.707),
    }
}
/// More or less colour at the same brightness.
fn colour3(c: Px, k: f32) -> Px {
    let y = luma(c);
    c.map(|v| y + (v - y) * k)
}
