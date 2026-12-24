//! Colour adjustments.
use super::{Cx, tools::*};
use rayon::prelude::*;

pub(super) fn run(id: &str, pic: &Pic, cx: &Cx) -> Option<Pic> {
    let p = &cx.p;
    Some(match id {
        "levels" => {
            let one = |page: &str| {
                let v = |k| p.on(page, k) / 255.;
                let (black, white) = (v("black"), v("white"));
                let (out, gamma) = ([v("outBlack"), v("outWhite")], 1. / p.on(page, "gamma"));
                move |x: f32| {
                    let t = ((x - black) / (white - black).max(1. / 255.))
                        .clamp(0., 1.)
                        .powf(gamma);
                    out[0] + (out[1] - out[0]) * t
                }
            };
            let (all, each) = (one(""), [one("r"), one("g"), one("b")]);
            pic.map(|_, _, c| std::array::from_fn(|k| each[k](all(c[k]))))
        }
        "exposure" => {
            let (gain, offset, gamma) = (p.n("exposure").exp2(), p.n("offset"), 1. / p.n("gamma"));
            pic.map(|_, _, c| c.map(|v| srgb((linear(v) * gain + offset).max(0.).powf(gamma))))
        }
        "balance" => {
            let page = |s: &str| ["cr", "mg", "yb"].map(|k| p.on(s, k) * 0.0025);
            let (s, m, h) = (page("s"), page("m"), page("h"));
            let keep = p.flag("keep");
            pic.map(|_, _, c| {
                let y = luma(c);
                let (ks, kh) = (1. - smooth(0., 0.6, y), smooth(0.4, 1., y));
                let km = 1. - (2. * y - 1.).powi(2);
                let out = std::array::from_fn(|k| c[k] + s[k] * ks + m[k] * km + h[k] * kh);
                if keep { with_luma(out, y) } else { out }
            })
        }
        "hsl" => {
            const PAGES: [&str; 6] = ["red", "yellow", "green", "cyan", "blue", "magenta"];
            let page = |s: &str| {
                [
                    p.on(s, "hue"),
                    p.on(s, "sat") * 0.01,
                    p.on(s, "light") * 0.01,
                ]
            };
            let (all, bands) = (page(""), PAGES.map(page));
            let tint = p.flag("colorize").then(|| [p.n("cHue"), p.pc("cSat")]);
            pic.map(|_, _, c| {
                let mut v = to_hsl(unit(c));
                if let Some([hue, sat]) = tint {
                    return shift([hue, sat, luma(unit(c))], all);
                }
                let at = v[0] / 60.;
                let (i, t) = (at as usize % 6, at.fract());
                let mut d = [0.; 3];
                for k in 0..3 {
                    // Grey has no hue to choose a band by.
                    d[k] = lerp(bands[i][k], bands[(i + 1) % 6][k], smooth(0., 1., t))
                        * smooth(0., 0.08, v[1]);
                }
                v = to_hsl(unit(shift(v, d)));
                shift(v, all)
            })
        }
        "bw" => {
            let w = ["red", "yellow", "green", "cyan", "blue", "magenta"].map(|k| p.pc(k));
            let tint = p.flag("tint").then(|| p.color("color"));
            pic.map(|_, _, c| {
                let y = six(unit(c), w).clamp(0., 1.);
                match tint {
                    Some(t) => with_luma(t, y),
                    None => [y; 3],
                }
            })
        }
        "photo-filter" => {
            let color = match p.choice("filter") {
                "warm" => [0.925, 0.541, 0.],
                "amber" => [0.98, 0.72, 0.36],
                "cool" => [0., 0.43, 1.],
                "sky" => [0.4, 0.68, 1.],
                "sepia" => [0.67, 0.48, 0.2],
                "sunset" => [1., 0.38, 0.22],
                "water" => [0., 0.76, 0.69],
                "forest" => [0.1, 0.55, 0.2],
                _ => p.color("color"),
            };
            let (t, keep) = (p.pc("density"), p.flag("keep"));
            pic.map(|_, _, c| {
                let out = mix(c, [c[0] * color[0], c[1] * color[1], c[2] * color[2]], t);
                if keep { with_luma(out, luma(c)) } else { out }
            })
        }
        "mixer" => {
            let rows =
                ["r", "g", "b"].map(|page| ["r", "g", "b", "c"].map(|k| p.on(page, k) * 0.01));
            let mono = p.flag("mono");
            pic.map(|_, _, c| {
                let out = rows.map(|m| m[0] * c[0] + m[1] * c[1] + m[2] * c[2] + m[3]);
                if mono { [out[0]; 3] } else { out }
            })
        }
        "selective" => {
            let page = |s: &str| ["c", "m", "y", "k"].map(|k| p.on(s, k) * 0.01);
            let hues = ["red", "yellow", "green", "cyan", "blue", "magenta"].map(page);
            let tones = ["white", "neutral", "black"].map(page);
            let relative = p.choice("method") == "relative";
            pic.map(|_, _, c| {
                let c = unit(c);
                let hi = c[0].max(c[1]).max(c[2]);
                let lo = c[0].min(c[1]).min(c[2]);
                let mid = c[0] + c[1] + c[2] - hi - lo;
                let mut out = c;
                let mut add = |v: &[f32; 4], k: f32| {
                    if k <= 0. {
                        return;
                    }
                    for i in 0..3 {
                        let ink = 1. - c[i];
                        // More black deepens every ink that is there.
                        let mut d = (-1. - v[i]) * v[3] - v[i];
                        d = if relative {
                            d * ink
                        } else {
                            d.clamp(-c[i], ink)
                        };
                        out[i] += d * k;
                    }
                };
                let sector = to_hsl(c)[0] / 60.;
                for (i, v) in hues.iter().enumerate() {
                    let far = (sector - i as f32)
                        .abs()
                        .min(6. - (sector - i as f32).abs());
                    if far < 1. {
                        // Primaries weigh by the lead of one channel, mixtures by two.
                        let k = if i % 2 == 0 { hi - mid } else { mid - lo };
                        add(v, k);
                    }
                }
                add(&tones[0], ((lo - 0.5) * 2.).max(0.));
                add(
                    &tones[1],
                    (1. - (hi - 0.5).abs() - (lo - 0.5).abs()).max(0.),
                );
                add(&tones[2], ((0.5 - hi) * 2.).max(0.));
                out
            })
        }
        "gradient-map" => {
            let hex = |v: u32| [v >> 16 & 255, v >> 8 & 255, v & 255].map(|c| c as f32 / 255.);
            let (a, b, c3) = match p.choice("preset") {
                "mono" => (hex(0x000000), hex(0x808080), hex(0xffffff)),
                "sepia" => (hex(0x1a0f08), hex(0x9a7048), hex(0xfff3da)),
                "blueprint" => (hex(0x04122e), hex(0x2a63a8), hex(0xf2f8ff)),
                "fire" => (hex(0x140000), hex(0xd8400a), hex(0xfff2a0)),
                "violet" => (hex(0x1d0a4a), hex(0xc0457a), hex(0xffb04a)),
                "forest" => (hex(0x06160e), hex(0x4f7d3c), hex(0xf0f2c8)),
                "rose" => (hex(0x2a0a1c), hex(0xd06a8a), hex(0xfff0ee)),
                "night" => (hex(0x0a0f2a), hex(0x4a5a90), hex(0xffd9b0)),
                _ => (p.color("color1"), p.color("color2"), p.color("color3")),
            };
            let (mid, reverse) = (p.pc("mid"), p.flag("reverse"));
            pic.map(|_, _, c| {
                let y = luma(c).clamp(0., 1.);
                let y = if reverse { 1. - y } else { y };
                if y < mid {
                    mix(a, b, y / mid)
                } else {
                    mix(b, c3, (y - mid) / (1. - mid))
                }
            })
        }
        "invert" => pic.map(|_, _, c| c.map(|v| 1. - v)),
        "posterize" => {
            let n = p.n("levels").round() - 1.;
            pic.map(|_, _, c| c.map(|v| (v.clamp(0., 1.) * (n + 1.)).floor().min(n) / n))
        }
        "threshold" => {
            let t = p.n("level") / 255.;
            pic.map(|_, _, c| [f32::from(luma(c) >= t); 3])
        }
        "shadow-highlight" => {
            let around = pic.gray().blur(cx.len("radius"));
            let (s, sw) = (p.pc("shadow"), p.pc("shadowWidth"));
            let (h, hw) = (p.pc("highlight"), p.pc("highlightWidth"));
            let (color, contrast) = (p.pc("color"), p.pc("contrast"));
            pic.map(|x, y, c| {
                let l = around.v[y * pic.w + x];
                let ks = s * (1. - smooth(0., sw.max(0.02), l));
                let kh = h * smooth(1. - hw.max(0.02), 1., l);
                let g = (-1.6 * ks + 1.6 * kh).exp2();
                let y0 = luma(c).clamp(0., 1.);
                let mut y1 = y0.max(1e-5).powf(g);
                y1 += contrast * (y1 - 0.5) * (1. - (2. * y1 - 1.).powi(2)) * 0.8;
                // Brighter shadows keep their colour strength.
                let k = lerp(1., y1 / y0.max(1e-3), 0.75).clamp(0., 4.);
                let k = k * (1. + color * (ks + kh));
                std::array::from_fn(|i| y1 + (c[i] - y0) * k)
            })
        }
        "hdr-toning" => {
            let y = pic.gray().map(|v| (v.max(0.) + 0.003).log2());
            let base = edge_blur(&y, cx.len("radius"));
            let (strength, detail) = (p.n("strength"), p.pc("detail"));
            let (gamma, ev) = (1. / p.n("gamma"), p.n("exposure") / 2.2);
            let (sh, hl) = (p.pc("shadow"), p.pc("highlight"));
            let (vib, sat) = (p.pc("vibrance"), p.pc("saturation"));
            let mid = 0.45f32.log2();
            pic.map(|px, py, c| {
                let i = py * pic.w + px;
                let (b, d) = (base.v[i], y.v[i] - base.v[i]);
                let squeeze = 1. / (1. + 0.45 * strength);
                let mut l = mid + (b - mid) * squeeze + d * (1. + detail * strength.min(1.5)) + ev;
                let at = b.exp2();
                l += sh * (1. - smooth(0., 0.5, at)) + hl * smooth(0.5, 1., at);
                let target = (l.exp2() - 0.003).max(0.).powf(gamma);
                let y0 = luma(c).max(1e-4);
                colour(c.map(|v| v * target / y0), vib, sat)
            })
        }
        "equalize" => {
            let mut bins = vec![0f64; 2048];
            for c in &pic.px {
                bins[(luma(*c).clamp(0., 1.) * 2047.) as usize] += 1.;
            }
            let mut sum = 0.;
            let total = pic.px.len() as f64;
            let map: Vec<f32> = bins
                .iter()
                .map(|n| {
                    sum += n;
                    ((sum - n * 0.5) / total) as f32
                })
                .collect();
            pic.map(|_, _, c| {
                let y = luma(c).clamp(0., 1.);
                let at = y * 2047.;
                let i = (at as usize).min(2046);
                let target = lerp(map[i], map[i + 1], at - i as f32);
                let k = target / y.max(1e-3);
                std::array::from_fn(|n| target + (c[n] - y) * k.clamp(0.3, 3.))
            })
        }
        "auto" => {
            let clip = p.pc("clip");
            let bins = pic.spread();
            let ends = |b: &[u32]| {
                let total: u32 = b.iter().sum();
                let cut = (total as f32 * clip).ceil().max(1.) as u32;
                let find = |iter: &mut dyn Iterator<Item = (usize, &u32)>| {
                    let mut sum = 0;
                    for (i, n) in iter {
                        sum += n;
                        if sum >= cut {
                            return i as f32 / 1023.;
                        }
                    }
                    0.
                };
                let lo = find(&mut b.iter().enumerate());
                let hi = find(&mut b.iter().enumerate().rev());
                if hi - lo < 0.02 { (0., 1.) } else { (lo, hi) }
            };
            let each = [ends(&bins[0]), ends(&bins[1]), ends(&bins[2])];
            let mode = p.choice("mode");
            let e = if mode == "contrast" {
                let lo = each.iter().map(|e| e.0).fold(1., f32::min);
                let hi = each.iter().map(|e| e.1).fold(0., f32::max);
                [(lo, hi); 3]
            } else {
                each
            };
            let out =
                pic.map(|_, _, c| std::array::from_fn(|k| (c[k] - e[k].0) / (e[k].1 - e[k].0)));
            if mode == "color" {
                // Neutral midtones, on top of the stretched channels.
                let mean = out.px.iter().map(|c| unit(*c)).fold([0f64; 4], |a, c| {
                    let y = luma(c);
                    let k = f64::from(smooth(0.1, 0.4, y) * (1. - smooth(0.6, 0.95, y)));
                    [
                        a[0] + f64::from(c[0]) * k,
                        a[1] + f64::from(c[1]) * k,
                        a[2] + f64::from(c[2]) * k,
                        a[3] + k,
                    ]
                });
                if mean[3] > 1. {
                    let m = [0, 1, 2].map(|k| (mean[k] / mean[3]) as f32);
                    let y = luma(m);
                    let g = m.map(|v| (y.ln() / v.clamp(0.02, 0.98).ln()).clamp(0.6, 1.6));
                    return Some(
                        out.map(|_, _, c| std::array::from_fn(|k| c[k].max(0.).powf(g[k]))),
                    );
                }
            }
            out
        }
        "match-color" => {
            let other = cx.other.as_ref()?;
            let (a, b) = (stats(pic), stats(other));
            let (lum, amount) = (p.pc("luminance"), p.pc("intensity"));
            let (keep, neutral) = (p.pc("fade"), p.flag("neutral"));
            pic.map(|_, _, c| {
                let v = opponent(c);
                let out: Px = std::array::from_fn(|k| {
                    let goal = if neutral && k > 0 { 0. } else { b.0[k] };
                    let ratio = (b.1[k] / a.1[k].max(1e-4)).clamp(0.2, 5.);
                    let t = (v[k] - a.0[k]) * ratio + goal;
                    if k == 0 { t * lum } else { t * amount }
                });
                mix(from_opponent(out), c, keep)
            })
        }
        "replace-color" => {
            let goal = opponent(p.color("color"));
            let width = 0.02 + p.n("fuzz") / 200. * 0.5;
            let d = [p.n("hue"), p.pc("sat"), p.pc("light")];
            pic.map(|_, _, c| {
                let v = opponent(c);
                let far = ((v[0] - goal[0]) * 0.5).hypot((v[1] - goal[1]).hypot(v[2] - goal[2]));
                let k = 1. - smooth(width * 0.4, width, far);
                if k <= 0. {
                    c
                } else {
                    mix(c, shift(to_hsl(unit(c)), d), k)
                }
            })
        }
        "look" => {
            let l = look(p.choice("look"));
            let t = p.pc("amount");
            pic.map(|_, _, c| {
                let y = luma(c).clamp(0., 1.);
                let mut v = c.map(|v| v.clamp(0., 1.));
                v = v.map(|v| {
                    let s = v * v * (3. - 2. * v);
                    lerp(v, s, l.contrast) * l.gain
                });
                let y1 = luma(v);
                v = v.map(|v| y1 + (v - y1) * l.sat);
                let (s, h) = (1. - smooth(0., 0.7, y), smooth(0.3, 1., y));
                v = std::array::from_fn(|k| v[k] + l.shadow[k] * s + l.high[k] * h);
                v = v.map(|v| l.fade + v * (1. - l.fade * 1.4));
                mix(c, v, t)
            })
        }
        "zones" => {
            let page = |s: &str| {
                let (t, g) = (p.on(s, "temp") * 0.003, p.on(s, "tint") * 0.003);
                (
                    p.on(s, "exposure"),
                    p.on(s, "sat") * 0.01,
                    [t + g * 0.5, -g, -t + g * 0.5],
                )
            };
            let list = ["black", "dark", "shadow", "light", "high", "spec"].map(page);
            let all = page("global");
            // Each zone covers part of the stops below white and fades into the next.
            const AT: [f32; 6] = [-7., -5., -3.2, -1.6, -0.6, 0.];
            pic.map(|_, _, c| {
                let lin = c.map(linear);
                let stop = luma(lin).max(1e-4).log2();
                let (mut ev, mut sat, mut col) = all;
                for (i, z) in list.iter().enumerate() {
                    let low = if i == 0 {
                        1.
                    } else {
                        smooth(AT[i - 1], AT[i], stop)
                    };
                    let high = if i == 5 {
                        1.
                    } else {
                        1. - smooth(AT[i], AT[i + 1], stop)
                    };
                    let k = low * high;
                    ev += z.0 * k;
                    sat += z.1 * k;
                    for n in 0..3 {
                        col[n] += z.2[n] * k;
                    }
                }
                let v: Px = std::array::from_fn(|k| lin[k] * (ev + col[k] * 3.).exp2());
                let y = luma(v);
                v.map(|v| srgb((y + (v - y) * (1. + sat).max(0.)).max(0.)))
            })
        }
        "log-wheels" => {
            let page = |s: &str| {
                let y = p.on(s, "y");
                ["r", "g", "b"].map(|k| (p.on(s, k) + y) * 0.003)
            };
            let (s, m, h, o) = (page("s"), page("m"), page("h"), page("o"));
            let low = p.pc("low");
            let high = p.pc("high").max(low + 0.02);
            pic.map(|_, _, c| {
                let y = luma(c);
                let ks = 1. - smooth(low * 0.5, low * 1.5 + 0.01, y);
                let kh = smooth(high - (1. - high) * 0.5, high + (1. - high) * 0.5 + 0.01, y);
                let km = (1. - ks - kh).max(0.);
                std::array::from_fn(|k| c[k] + o[k] + s[k] * ks + m[k] * km + h[k] * kh)
            })
        }
        "versus" => {
            let page = |s: &str| [0, 1, 2, 3, 4].map(|i| p.on(s, &format!("v{i}")) * 0.01);
            let (ls, ss, sl) = (page("ls"), page("ss"), page("sl"));
            let at = |v: &[f32; 5], x: f32| {
                let x = x.clamp(0., 1.) * 4.;
                let i = (x as usize).min(3);
                lerp(v[i], v[i + 1], smooth(0., 1., x - i as f32))
            };
            pic.map(|_, _, c| {
                let y = luma(c);
                let hi = c[0].max(c[1]).max(c[2]);
                let lo = c[0].min(c[1]).min(c[2]);
                let s = if hi > 1e-4 { (hi - lo) / hi } else { 0. };
                let k = (1. + at(&ls, y)) * (1. + at(&ss, s));
                let g = 1. + at(&sl, s);
                c.map(|v| (y + (v - y) * k) * g)
            })
        }
        "color-space" => {
            let from = p.choice("from").to_owned();
            let to = p.choice("to").to_owned();
            let (gain, gamma) = (p.n("exposure").exp2(), 1. / p.n("gamma"));
            pic.map(|_, _, c| {
                let v = c.map(|v| decode(&from, v) * gain);
                tone_map(&to, v).map(|v| srgb(v.max(0.)).powf(gamma))
            })
        }
        _ => return None,
    })
}

fn shift(v: Px, d: Px) -> Px {
    let s = if d[1] > 0. {
        v[1] / (1. - d[1] * 0.99).max(0.01)
    } else {
        v[1] * (1. + d[1])
    };
    let c = from_hsl([v[0] + d[0], s, v[2]]);
    if d[2] >= 0. {
        mix(c, [1.; 3], d[2])
    } else {
        c.map(|v| v * (1. + d[2]))
    }
}
/// Black and white from six colour weights, as a sum of the grey share, the
/// two-colour share and the pure share of a colour.
fn six(c: Px, w: [f32; 6]) -> f32 {
    let hi = c[0].max(c[1]).max(c[2]);
    let lo = c[0].min(c[1]).min(c[2]);
    let mid = c[0] + c[1] + c[2] - hi - lo;
    let pure = if c[0] == hi {
        0
    } else if c[1] == hi {
        2
    } else {
        4
    };
    let pair = if c[2] == lo {
        1
    } else if c[0] == lo {
        3
    } else {
        5
    };
    lo + (mid - lo) * w[pair] + (hi - mid) * w[pure]
}
pub(super) fn linear(v: f32) -> f32 {
    let a = v.abs();
    let l = if a <= 0.04045 {
        a / 12.92
    } else {
        ((a + 0.055) / 1.055).powf(2.4)
    };
    l.copysign(v)
}
pub(super) fn srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    }
}
pub(super) fn colour(c: Px, vibrance: f32, saturation: f32) -> Px {
    let y = luma(c);
    let hi = c[0].max(c[1]).max(c[2]);
    let lo = c[0].min(c[1]).min(c[2]);
    let s = if hi > 1e-4 {
        ((hi - lo) / hi).clamp(0., 1.)
    } else {
        0.
    };
    let k = (1. + saturation) * (1. + vibrance * (1. - s));
    c.map(|v| y + (v - y) * k)
}
/// Blur that stops at strong edges, from a stack of weighted blurs.
fn edge_blur(y: &Map, sigma: f32) -> Map {
    // Guided filter with the picture as its own guide.
    let r = sigma.round().max(1.) as usize;
    let both: Vec<[f32; 2]> = y.v.par_iter().map(|v| [*v, v * v]).collect();
    let mean = box_blur(y.w, y.h, &both, r);
    let ab: Vec<[f32; 2]> = mean
        .par_iter()
        .map(|m| {
            let var = (m[1] - m[0] * m[0]).max(0.);
            let a = var / (var + 0.15);
            [a, m[0] * (1. - a)]
        })
        .collect();
    let ab = box_blur(y.w, y.h, &ab, r);
    Map {
        w: y.w,
        h: y.h,
        v: (0..y.v.len())
            .into_par_iter()
            .map(|i| ab[i][0] * y.v[i] + ab[i][1])
            .collect(),
    }
}
/// Brightness and two colour axes, for comparing colours.
pub(super) fn opponent(c: Px) -> Px {
    let y = luma(c);
    [y, (c[0] - y) * 0.713, (c[2] - y) * 0.564]
}
fn from_opponent(v: Px) -> Px {
    let r = v[0] + v[1] / 0.713;
    let b = v[0] + v[2] / 0.564;
    [r, (v[0] - 0.299 * r - 0.114 * b) / 0.587, b]
}
fn stats(p: &Pic) -> (Px, Px) {
    let n = p.px.len().max(1) as f64;
    let (sum, sq) =
        p.px.par_iter()
            .map(|c| {
                let v = opponent(*c).map(f64::from);
                (v, v.map(|v| v * v))
            })
            .reduce(
                || ([0.; 3], [0.; 3]),
                |a, b| {
                    (
                        std::array::from_fn(|k| a.0[k] + b.0[k]),
                        std::array::from_fn(|k| a.1[k] + b.1[k]),
                    )
                },
            );
    let mean = sum.map(|s| s / n);
    let dev = std::array::from_fn(|k| (sq[k] / n - mean[k] * mean[k]).max(0.).sqrt() as f32);
    (mean.map(|m| m as f32), dev)
}

struct Look {
    shadow: Px,
    high: Px,
    contrast: f32,
    sat: f32,
    fade: f32,
    gain: f32,
}
fn look(id: &str) -> Look {
    let l = |shadow, high, contrast, sat, fade, gain| Look {
        shadow,
        high,
        contrast,
        sat,
        fade,
        gain,
    };
    match id {
        "bleach" => l([0., 0., 0.01], [0.01, 0.01, 0.], 0.9, 0.4, 0., 1.05),
        "cross" => l([-0.03, 0.01, 0.09], [0.06, 0.06, -0.09], 0.6, 1.2, 0., 1.02),
        "faded" => l([0.03, 0.02, 0.05], [0.03, 0.01, -0.03], -0.1, 0.72, 0.1, 1.),
        "noir" => l([0., 0., 0.], [0., 0., 0.], 1., 0., 0., 0.98),
        "moon" => l([-0.03, 0., 0.08], [-0.08, -0.02, 0.05], 0.2, 0.45, 0., 0.72),
        "candle" => l([0.05, 0.01, -0.04], [0.1, 0.02, -0.14], 0.3, 1.05, 0., 0.94),
        "fall" => l([0.04, 0., -0.03], [0.08, 0.02, -0.08], 0.25, 1.12, 0., 1.),
        "foggy" => l(
            [0.02, 0.04, 0.07],
            [-0.03, 0., 0.02],
            -0.3,
            0.55,
            0.14,
            0.88,
        ),
        "fuji" => l(
            [-0.02, 0.02, 0.01],
            [0.01, 0.02, -0.02],
            0.35,
            1.18,
            0.,
            1.02,
        ),
        "edgy" => l([-0.02, 0., 0.02], [0.09, 0.04, -0.07], 0.85, 0.8, 0., 1.),
        "dusk" => l([0.02, -0.02, 0.09], [0.1, 0., 0.02], 0.2, 0.95, 0.03, 0.9),
        "cyber" => l([0.06, -0.04, 0.14], [-0.06, 0.04, 0.1], 0.55, 1.3, 0., 0.98),
        "vintage" => l([0.05, 0.02, 0.], [0.05, 0.03, -0.06], 0.15, 0.78, 0.07, 1.),
        "pastel" => l([0.05, 0.03, 0.06], [0.01, 0., 0.02], -0.4, 0.8, 0.12, 1.08),
        "late" => l(
            [0., -0.01, 0.03],
            [0.09, 0.03, -0.09],
            0.3,
            1.08,
            0.02,
            1.02,
        ),
        _ => l([-0.04, 0.02, 0.06], [0.07, 0.01, -0.06], 0.45, 1.05, 0., 1.),
    }
}

/// Camera curves to scene light, from the makers' published formulas.
fn decode(from: &str, x: f32) -> f32 {
    match from {
        "linear" => x,
        "slog3" => {
            if x >= 171.210_3 / 1023. {
                10f32.powf((x * 1023. - 420.) / 261.5) * 0.19 - 0.01
            } else {
                (x * 1023. - 95.) * 0.01125 / (171.210_3 - 95.)
            }
        }
        "vlog" => {
            if x < 0.181 {
                (x - 0.125) / 5.6
            } else {
                10f32.powf((x - 0.598_206) / 0.241_514) - 0.00873
            }
        }
        "logc3" => {
            let (cut, a, b, c, d, e, f) = (
                0.010591, 5.555556, 0.052272, 0.247190, 0.385537, 5.367655, 0.092809,
            );
            if x > e * cut + f {
                (10f32.powf((x - d) / c) - b) / a
            } else {
                (x - f) / e
            }
        }
        "clog3" => {
            if x < 0.097_465_47 {
                -(10f32.powf((0.128_1 - x) / 0.367_268_45) - 1.) / 14.98325
            } else if x <= 0.152_775_1 {
                (x - 0.125_122_2) / 1.975_479_8
            } else {
                (10f32.powf((x - 0.122_405_37) / 0.367_268_45) - 1.) / 14.98325
            }
        }
        "acescct" => {
            if x > 0.155_251_14 {
                (x * 17.52 - 9.72).exp2()
            } else {
                (x - 0.072_905_54) / 10.540_238
            }
        }
        _ => linear(x),
    }
}
fn tone_map(to: &str, c: Px) -> Px {
    match to {
        // A fit of the ACES reference and output transforms (S. Hill, MIT).
        "aces" => {
            let c = c.map(|v| v.max(0.));
            let a = [
                0.59719 * c[0] + 0.35458 * c[1] + 0.04823 * c[2],
                0.07600 * c[0] + 0.90834 * c[1] + 0.01566 * c[2],
                0.02840 * c[0] + 0.13383 * c[1] + 0.83777 * c[2],
            ];
            let b = a.map(|v| {
                (v * (v + 0.0245786) - 0.000090537) / (v * (0.983729 * v + 0.432951) + 0.238081)
            });
            [
                1.60475 * b[0] - 0.53108 * b[1] - 0.07367 * b[2],
                -0.10208 * b[0] + 1.10813 * b[1] - 0.00605 * b[2],
                -0.00327 * b[0] - 0.07276 * b[1] + 1.07602 * b[2],
            ]
        }
        "reinhard" => {
            let y = luma(c).max(1e-5);
            let k = (1. + y / 16.) / (1. + y) * 1.6;
            c.map(|v| v * k)
        }
        "filmic" => {
            let f = |x: f32| {
                let x = x.max(0.);
                (x * (0.22 * x + 0.03) + 0.002) / (x * (0.22 * x + 0.3) + 0.06) - 0.02 / 0.6
            };
            let white = f(11.2);
            c.map(|v| f(v * 2.) / white)
        }
        _ => c,
    }
}
