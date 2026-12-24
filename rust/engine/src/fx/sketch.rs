//! Drawings and prints in two colours.
use super::{
    Cx,
    art::{hatch, stroke_dir},
    stylize::texture,
    tools::*,
};
use std::f32::consts::{PI, SQRT_2};

pub(super) fn run(id: &str, pic: &Pic, cx: &Cx) -> Option<Pic> {
    let p = &cx.p;
    let u = cx.u;
    let i = |x: usize, y: usize| y * pic.w + x;
    let (ink, paper) = (p.color("color1"), p.color("color2"));
    let two = |m: &Map| pic.map(|x, y, _| mix(ink, paper, m.v[y * pic.w + x].clamp(0., 1.)));
    let up = (0.707f32, -0.707f32);
    let down = (0.707f32, 0.707f32);
    let g = pic.gray();
    Some(match id {
        "bas-relief" => {
            let r = ((16. - p.n("detail")) * 0.25 + p.n("smooth") * 0.4) * u;
            let m = g.blur(r).relief(p.n("angle"), 16. * r.max(0.5).sqrt());
            two(&m.map(|v| 0.5 + 0.5 * v))
        }
        "chalk-charcoal" => {
            let (coal, chalk) = (p.n("charcoal") / 20., p.n("chalk") / 20.);
            let press = 0.7 + p.n("pressure") * 0.25;
            let soft = g.blur(1.2 * u);
            let (a, b) = (
                hatch(pic, up, 26. * u, 2. * u, 3),
                hatch(pic, down, 26. * u, 2. * u, 9),
            );
            pic.map(|x, y, _| {
                let n = i(x, y);
                let l = soft.v[n];
                let dark = smooth(
                    0.,
                    0.5,
                    (0.18 + 0.55 * coal - l) * press + 0.18 + a.v[n] * 0.2,
                );
                let light = smooth(
                    0.,
                    0.5,
                    (l - 0.82 + 0.55 * chalk) * press + 0.18 + b.v[n] * 0.2,
                );
                mix(mix([0.55; 3], paper, light), ink, dark)
            })
        }
        "charcoal" => {
            let wide = p.n("width") * u;
            let detail = (6. - p.n("detail")) * 0.5 * u;
            let soft = g.blur(detail);
            let edge = g.edges(0.8 * u + detail * 0.5);
            let a = hatch(pic, up, 40. * u, wide, 3);
            let t = p.pc("balance");
            let m = g.make(|x, y| {
                let n = i(x as usize, y as usize);
                let tone = smooth(t - 0.45, t + 0.35, soft.v[n] + a.v[n] * 0.24);
                tone.min(1.) * (1. - 0.9 * smooth(0.06, 0.35, edge.v[n]))
            });
            two(&m)
        }
        "chrome" => {
            let r = (1.5 + p.n("smooth") * 1.6 + (10. - p.n("detail")) * 0.8) * u;
            let soft = g.blur(r);
            let slope = soft.relief(120., 20.);
            pic.map(|x, y, _| {
                let n = i(x, y);
                let v = slope.v[n] * 0.5 + soft.v[n] * 2.2;
                let c = 0.5 + 0.5 * (v * PI * 2.4).sin();
                let c = smooth(0.05, 0.95, c) * 0.9 + 0.05 + 0.25 * smooth(0.55, 0.95, slope.v[n]);
                [c * 0.98, c, c * 1.03]
            })
        }
        "conte" => {
            let (front, back) = (p.n("front") / 15., p.n("back") / 15.);
            let soft = g.blur(1.4 * u);
            let tex = texture(pic, "canvas", u).relief(120., 4.);
            let k = p.n("relief") / 50.;
            pic.map(|x, y, _| {
                let n = i(x, y);
                let l = soft.v[n] + tex.v[n] * 0.12 * (0.4 + k);
                let dark = smooth(0.25 + 0.4 * front, 0.05 * front, l);
                let light = smooth(0.95 - 0.4 * back, 1., l);
                let c = mix(mix([0.6, 0.58, 0.54], paper, light), ink, dark);
                let t = tex.v[n] * k * 0.3;
                c.map(|v| v + t)
            })
        }
        "graphic-pen" => {
            let dir = stroke_dir(p.choice("dir"));
            let a = hatch(pic, dir, (4. + p.n("length") * 3.) * u, 1.3 * u, 5);
            let soft = g.blur(0.8 * u);
            let t = p.pc("balance");
            let m = g.make(|x, y| {
                let n = i(x as usize, y as usize);
                smooth(-0.06, 0.06, soft.v[n] - t + a.v[n] * 0.42)
            });
            two(&m)
        }
        "halftone-pattern" => {
            let size = (3. + p.n("size") * 2.4) * u.max(0.4);
            let k = 1. + p.n("contrast") / 8.;
            let kind = p.choice("kind").to_owned();
            let (x0, y0) = (pic.w as f32 * 0.5, pic.h as f32 * 0.5);
            let soft = g.blur(size * 0.2);
            let m = g.make(|x, y| {
                let wave = match kind.as_str() {
                    "line" => (y / size * 2. * PI).cos(),
                    "circle" => ((x - x0).hypot(y - y0) / size * 2. * PI).cos(),
                    _ => {
                        ((x + y) / size * PI * SQRT_2).cos() * 0.5
                            + ((x - y) / size * PI * SQRT_2).cos() * 0.5
                    }
                };
                0.5 + (soft.v[i(x as usize, y as usize)] - 0.5 + wave * 0.42) * k
            });
            two(&m)
        }
        "note-paper" => {
            let t = 0.15 + p.n("balance") / 50. * 0.7;
            let grainy = p.n("grain") / 20.;
            let level = g
                .blur(3. * u)
                .map(|v| smooth(t - 0.03, t + 0.03, v))
                .blur(1. * u);
            let light = level.relief(120., 5.);
            let k = p.n("relief") / 25.;
            pic.map(|x, y, _| {
                let n = i(x, y);
                let (fx, fy) = (x as f32, y as f32);
                let noise = grain(fx, fy, (1.8 * u).max(1.), 5, true) * 0.05 * grainy
                    + (clouds(fx / (20. * u), fy / (20. * u), 4, 3) - 0.5) * 0.15 * grainy;
                let c = mix(ink, paper, 0.25 + 0.75 * level.v[n]);
                c.map(|v| v + noise + light.v[n] * k * 0.45)
            })
        }
        "photocopy" => {
            let r = (25. - p.n("detail")) * 0.6 * u;
            let (near, far) = (g.blur(0.7 * u), g.blur(r.max(1.5)));
            let k = 4. + p.n("dark") * 0.7;
            let m = g.make(|x, y| {
                let n = i(x as usize, y as usize);
                1. - ((far.v[n] - near.v[n] - 0.012) * k).clamp(0., 1.)
            });
            two(&m)
        }
        "plaster" => {
            let t = 0.15 + p.n("balance") / 50. * 0.7;
            let r = (1. + p.n("smooth") * 0.9) * u;
            let level = g
                .blur(r)
                .map(|v| smooth(t - 0.06, t + 0.06, v))
                .blur(r * 0.8);
            let light = level.relief(p.n("angle"), 6. * r.max(0.7).sqrt());
            pic.map(|x, y, _| {
                let n = i(x, y);
                let c = mix(ink, paper, 0.3 + 0.55 * level.v[n]);
                let l = light.v[n];
                c.map(|v| v + l * 0.5 * if l > 0. { 1. - v } else { v })
            })
        }
        "reticulation" => {
            let size = (1. + (50. - p.n("density")) * 0.08) * u.max(0.5) * 1.6;
            let (front, back) = (p.n("front") / 50., p.n("back") / 50.);
            let soft = g.blur(1. * u);
            let m = g.make(|x, y| {
                let c = cell(x, y, size.max(1.4), 9);
                let l = soft.v[i(x as usize, y as usize)];
                let dot = (c.near / size).min(1.);
                let k = lerp(0.1 + 0.5 * (1. - front), 1. - back * 0.6, l);
                smooth(-0.25, 0.25, k - dot * 0.9 + 0.12)
            });
            two(&m)
        }
        "stamp" => {
            let t = 0.1 + p.n("balance") / 50. * 0.8;
            let soft = g.blur(p.n("smooth") * 0.6 * u);
            let m = g.make(|x, y| {
                let n = (clouds(x / (5. * u).max(1.), y / (5. * u).max(1.), 3, 3) - 0.5) * 0.05;
                smooth(t - 0.02, t + 0.02, soft.v[i(x as usize, y as usize)] + n)
            });
            two(&m)
        }
        "torn-edges" => {
            let t = 0.1 + p.n("balance") / 50. * 0.8;
            let soft = g.blur((16. - p.n("smooth")) * 0.25 * u);
            let k = 0.4 / p.n("contrast");
            let rough = (16. - p.n("smooth")) * 0.012 + 0.04;
            let m = g.make(|x, y| {
                let n = clouds(x / (16. * u), y / (16. * u), 3, 5) - 0.5;
                smooth(
                    t - k,
                    t + k,
                    soft.v[i(x as usize, y as usize)] + n * rough * 4.,
                )
            });
            two(&m)
        }
        "water-paper" => {
            let long = p.n("length") * u;
            let a = streak(pic, long * 0.6, |_, _| (1., 0.));
            let b = streak(pic, long * 0.6, |_, _| (0., 1.));
            let (bright, contrast) = (p.pc("bright") + 0.4, 0.5 + p.pc("contrast") * 0.75);
            pic.map(|x, y, _| {
                let n = i(x, y);
                let (fx, fy) = (x as f32, y as f32);
                let fibre = noise(fx / long.max(2.), fy / (1.6 * u).max(1.), 3)
                    + noise(fx / (1.6 * u).max(1.), fy / long.max(2.), 5)
                    - 1.;
                let c = mix(a.px[n], b.px[n], (0.5 + fibre).clamp(0., 1.));
                c.map(|v| ((v - 0.5) * contrast + 0.5) * bright + fibre * 0.12)
            })
        }
        _ => return None,
    })
}
