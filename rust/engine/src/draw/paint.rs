//! Painting layers: brush strokes and retouching, each kept as what the hand
//! did. The strokes are carried out in order whenever the photo is drawn, on
//! a layer of their own, so the photo below never changes.
use super::{
    Ink, Sheet, repair,
    warp::{invert, project, square_to},
};
use crate::{
    effects::{FULL, Work},
    fx::tools::{Pic, Px, clouds, from_hsl, hash, lerp, luma, mix, noise, smooth, to_hsl, unit},
    layers::{Blend, blend_px, hex},
    selection,
    settings::{flag, number},
};
use anyhow::Result;
use rayon::prelude::*;
use serde_json::{Value, json};
use std::{
    hash::{Hash, Hasher},
    sync::{Arc, Mutex},
};

pub const TOOLS: [&str; 24] = [
    "brush", "pencil", "erase", "clone", "heal", "spot", "patch", "move", "fill", "pattern",
    "blur", "sharpen", "smudge", "dodge", "burn", "sponge", "replace", "mixer", "history", "art",
    "bucket", "gradient", "redeye", "peteye",
];
pub const TIPS: [&str; 10] = [
    "round", "flat", "square", "star", "heart", "drop", "petal", "spray", "chalk", "bristle",
];
pub const MAX_STROKES: usize = 600;
const MAX_POINTS: usize = 4000;

/// A part of the canvas and how strongly a stroke touches each pixel of it.
struct Area {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    a: Vec<f32>,
}
impl Area {
    /// The pixels from (x0, y0) to (x1, y1), cut to the canvas.
    fn new(x0: f32, y0: f32, x1: f32, y1: f32, w: usize, h: usize) -> Option<Self> {
        let cut = |v: f32, n: usize| v.clamp(0., n as f32) as usize;
        let (x, y) = (cut(x0.floor(), w), cut(y0.floor(), h));
        let (r, b) = (cut(x1.ceil(), w), cut(y1.ceil(), h));
        (r > x && b > y).then(|| Self {
            x,
            y,
            w: r - x,
            h: b - y,
            a: vec![0.; (r - x) * (b - y)],
        })
    }
    fn each(&mut self, f: impl Fn(f32, f32) -> f32 + Sync) {
        let (x0, y0, w) = (self.x, self.y, self.w);
        self.a.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, a) in row.iter_mut().enumerate() {
                *a = f((x0 + x) as f32 + 0.5, (y0 + y) as f32 + 0.5);
            }
        });
    }
}

/// The painting so far and what lies below it.
struct Canvas<'a> {
    sheet: Sheet,
    under: &'a Pic,
    /// The photo before the first layer.
    base: &'a Pic,
    short: f32,
}

/// One stroke with its settings in pixels.
struct Stroke<'a> {
    v: &'a Value,
    /// Points and the brush's radius at each.
    p: Vec<([f32; 2], f32)>,
    r: f32,
    hard: f32,
    /// Opacity times flow.
    k: f32,
    color: Px,
    tip: &'a str,
    turn: f32,
    round: f32,
    seed: u32,
    u: f32,
}

impl<'a> Stroke<'a> {
    fn new(v: &'a Value, w: usize, h: usize) -> Self {
        let short = w.min(h) as f32;
        let r = (number(v, "size", 0.0005, 2., 0.04) as f32 * short / 2.).max(0.35);
        let press = flag(v, "press");
        let p = v["p"]
            .as_array()
            .into_iter()
            .flatten()
            .take(MAX_POINTS)
            .filter_map(|p| {
                let at = |i: usize| p[i].as_f64().filter(|n| n.is_finite()).map(|n| n as f32);
                let force = at(2).unwrap_or(1.).clamp(0.02, 1.);
                Some((
                    [at(0)? * w as f32, at(1)? * h as f32],
                    if press { r * force } else { r },
                ))
            })
            .collect();
        Self {
            v,
            p,
            r,
            hard: number(v, "hard", 0., 100., 80.) as f32 / 100.,
            k: (number(v, "opacity", 0., 100., 100.) * number(v, "flow", 1., 100., 100.) / 1e4)
                as f32,
            color: color(v, "color").unwrap_or([0.; 3]),
            tip: v["tip"].as_str().unwrap_or("round"),
            turn: number(v, "angle", -180., 180., 0.) as f32,
            round: number(v, "round", 5., 100., 100.) as f32 / 100.,
            seed: number(v, "seed", 0., 1e6, 1.) as u32,
            u: w.max(h) as f32 / 2000.,
        }
    }
    fn n(&self, key: &str, lo: f64, hi: f64, def: f64) -> f32 {
        number(self.v, key, lo, hi, def) as f32
    }
    /// How strongly a round brush covers a point `q` radii from its middle.
    fn profile(&self, q: f32, r: f32) -> f32 {
        if q >= 1. + 0.5 / r {
            return 0.;
        }
        let soft = (1. - self.hard) * r;
        if soft <= 1. {
            ((1. - q) * r + 0.5).clamp(0., 1.)
        } else {
            1. - smooth(self.hard, 1., q)
        }
    }
    /// Straightens the brush's own shape: its angle and how flat it is.
    fn local(&self, x: f32, y: f32) -> (f32, f32) {
        if self.round >= 1. {
            return (x, y);
        }
        let (sn, cs) = self.turn.to_radians().sin_cos();
        (x * cs + y * sn, (y * cs - x * sn) / self.round)
    }
    fn reach(&self) -> Option<[f32; 4]> {
        let first = self.p.first()?;
        let mut b = [first.0[0], first.0[1], first.0[0], first.0[1]];
        for ([x, y], _) in &self.p {
            b = [b[0].min(*x), b[1].min(*y), b[2].max(*x), b[3].max(*y)];
        }
        let m = self.r * (1. + self.n("scatter", 0., 400., 0.) / 100.) * 1.5 + 2.;
        Some([b[0] - m, b[1] - m, b[2] + m, b[3] + m])
    }
    /// Single dabs instead of a line: for spaced brushes and figures.
    fn dabbed(&self) -> bool {
        self.n("spacing", 0., 500., 0.) > 0.
            || !matches!(self.tip, "round" | "flat" | "chalk" | "bristle")
    }

    /// The even stroke of a brush drawn along the points.
    fn line(&self, w: usize, h: usize) -> Option<Area> {
        let b = self.reach()?;
        let mut area = Area::new(b[0], b[1], b[2], b[3], w, h)?;
        let pieces: Vec<([f32; 2], [f32; 2], f32, f32)> = if self.p.len() == 1 {
            vec![(self.p[0].0, self.p[0].0, self.p[0].1, self.p[0].1)]
        } else {
            self.p
                .windows(2)
                .map(|s| (s[0].0, s[1].0, s[0].1, s[1].1))
                .collect()
        };
        // Neighbouring points in packs, to leave out what is far away.
        let packs: Vec<(&[_], [f32; 4])> = pieces
            .chunks(12)
            .map(|c| {
                let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
                for (p, q, r, s) in c {
                    let m = r.max(*s) + 1.;
                    for e in [p, q] {
                        b[0] = b[0].min(e[0] - m);
                        b[1] = b[1].min(e[1] - m);
                        b[2] = b[2].max(e[0] + m);
                        b[3] = b[3].max(e[1] + m);
                    }
                }
                (c, b)
            })
            .collect();
        let grain = (self.r * 0.12).max(1.2 * self.u);
        area.each(|x, y| {
            let mut best = 0f32;
            for (c, b) in &packs {
                if x < b[0] || y < b[1] || x > b[2] || y > b[3] {
                    continue;
                }
                for (p, q, r0, r1) in *c {
                    let (dx, dy) = self.local(q[0] - p[0], q[1] - p[1]);
                    let (px, py) = self.local(x - p[0], y - p[1]);
                    let len = dx * dx + dy * dy;
                    let t = if len > 0. {
                        ((px * dx + py * dy) / len).clamp(0., 1.)
                    } else {
                        0.
                    };
                    let r = lerp(*r0, *r1, t);
                    let d = (px - dx * t).hypot(py - dy * t);
                    let mut a = self.profile(d / r, r);
                    if a > best && self.tip == "bristle" {
                        // Hairs run along the stroke.
                        let side = (px * dy - py * dx) / len.sqrt().max(1e-3) / r;
                        let hair = noise(side * 9., 0.5, self.seed + 5);
                        a *= smooth(0.28, 0.5, hair + 0.15 * (1. - (d / r)));
                    }
                    best = best.max(a);
                }
                if best >= 1. {
                    break;
                }
            }
            if best > 0. && self.tip == "chalk" {
                let g = clouds(x / grain, y / grain, self.seed + 9, 3);
                best *= smooth(0.42, 0.6, g + best * 0.12);
            }
            best
        });
        Some(area)
    }

    /// Where the dabs of a spaced brush fall: position, radius, angle and
    /// a random number for colours.
    fn dabs(&self) -> Vec<([f32; 2], f32, f32, u32)> {
        let step = match self.n("spacing", 0., 500., 0.) {
            0. if self.tip == "spray" => 25.,
            0. => 100.,
            n => n,
        } / 100.
            * 2.;
        let scatter = self.n("scatter", 0., 400., 0.) / 100.;
        let sizes = self.n("sizeJitter", 0., 100., 0.) / 100.;
        let turns = self.n("angleJitter", 0., 100., 0.) / 100.;
        let follow = flag(self.v, "follow");
        let mut out = Vec::new();
        let mut left = 0.;
        let mut put = |at: [f32; 2], r: f32, way: f32| {
            let i = out.len() as i32;
            let rnd = |n: u32| hash(i, n as i32, self.seed + 71);
            let spin = rnd(1) * std::f32::consts::TAU;
            let far = rnd(2).sqrt() * scatter * r;
            out.push((
                [at[0] + spin.cos() * far, at[1] + spin.sin() * far],
                (r * (1. - sizes * rnd(3))).max(0.35),
                self.turn + if follow { way } else { 0. } + (rnd(4) - 0.5) * 360. * turns,
                i as u32,
            ));
        };
        let Some(first) = self.p.first() else {
            return Vec::new();
        };
        if self.p.len() == 1 {
            put(first.0, first.1, 0.);
        }
        for s in self.p.windows(2) {
            let ((a, r0), (b, r1)) = (s[0], s[1]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = dx.hypot(dy);
            if len <= 0. {
                continue;
            }
            let way = dy.atan2(dx).to_degrees();
            while left <= len {
                let t = left / len;
                let r = lerp(r0, r1, t);
                put([a[0] + dx * t, a[1] + dy * t], r, way);
                left += (r * step).max(0.5);
                if left > len + 1e9 {
                    break;
                }
            }
            left -= len;
        }
        out.truncate(20_000);
        out
    }

    /// Whatever the brush is, the area it touches.
    fn mask(&self, w: usize, h: usize) -> Option<Area> {
        if !self.dabbed() {
            return self.line(w, h);
        }
        let tip = Tip::new(self.tip);
        let b = self.reach()?;
        let mut area = Area::new(b[0], b[1], b[2], b[3], w, h)?;
        for (at, r, turn, i) in self.dabs() {
            tip.press(self, at, r, turn, i, w, h, |x, y, a| {
                let j = (y - area.y) * area.w + x - area.x;
                area.a[j] = area.a[j].max(a);
            });
        }
        Some(area)
    }
}

/// The figure of a dab, drawn once and then turned and scaled.
struct Tip {
    size: usize,
    a: Vec<f32>,
    kind: u8,
}
impl Tip {
    fn new(name: &str) -> Self {
        const SIZE: usize = 160;
        let figure = match name {
            "square" => Some(json!({"type": "rect"})),
            "star" => Some(json!({"type": "star"})),
            "heart" => Some(json!({"type": "heart"})),
            "drop" => Some(json!({"type": "drop"})),
            // A cherry petal, notched at its tip.
            "petal" => Some(json!({"type": "path", "paths": [{"closed": true, "points": [
                [0.5, 1.0, 0.0, 0.0, -0.18, -0.12], [0.2, 0.4, 0.0, 0.22, 0.0, -0.2],
                [0.4, 0.02, -0.08, 0.02, 0.0, 0.0], [0.5, 0.16],
                [0.6, 0.02, 0.0, 0.0, 0.08, 0.02], [0.8, 0.4, 0.0, -0.2, 0.0, 0.22]]}]})),
            _ => None,
        };
        let a = figure.map_or_else(Vec::new, |mut f| {
            for (k, v) in [("x", 0.5), ("y", 0.5), ("w", 0.98), ("h", 0.98)] {
                f[k] = json!(v);
            }
            super::shape::cover(&f, SIZE, SIZE)
        });
        Self {
            size: if a.is_empty() { 0 } else { SIZE },
            a,
            kind: u8::from(name == "spray"),
        }
    }
    /// Give every pixel a dab touches, with its strength.
    #[allow(clippy::too_many_arguments)]
    fn press(
        &self,
        s: &Stroke,
        at: [f32; 2],
        r: f32,
        turn: f32,
        nth: u32,
        w: usize,
        h: usize,
        mut give: impl FnMut(usize, usize, f32),
    ) {
        let reach = if self.size > 0 { r * 1.42 } else { r } + 1.;
        let range = |c: f32, n: usize| {
            (
                (c - reach).floor().clamp(0., n as f32) as usize,
                (c + reach).ceil().clamp(0., n as f32) as usize,
            )
        };
        let ((x0, x1), (y0, y1)) = (range(at[0], w), range(at[1], h));
        let (sn, cs) = turn.to_radians().sin_cos();
        if self.kind == 1 {
            // A cloud of droplets, denser in the middle.
            let dots = (r * r / (s.u * s.u * 40.)).sqrt().clamp(6., 60.) as i32;
            let dot = (0.9 * s.u).max(0.45);
            for i in 0..dots {
                let rnd = |n: u32| hash(i, nth as i32, s.seed + 300 + n);
                let (a, d) = (rnd(1) * std::f32::consts::TAU, rnd(2).powf(0.8) * r);
                let (cx, cy) = (at[0] + a.cos() * d, at[1] + a.sin() * d);
                let size = dot * (0.6 + rnd(3) * 1.2);
                let (l, t) = ((cx - size - 1.).max(0.), (cy - size - 1.).max(0.));
                for y in t as usize..((cy + size + 1.).max(0.) as usize + 1).min(h) {
                    for x in l as usize..((cx + size + 1.).max(0.) as usize + 1).min(w) {
                        let d = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy);
                        let k = (size - d + 0.5).clamp(0., 1.);
                        if k > 0. && x >= x0 && x < x1 && y >= y0 && y < y1 {
                            give(x, y, k);
                        }
                    }
                }
            }
            return;
        }
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = (x as f32 + 0.5 - at[0], y as f32 + 0.5 - at[1]);
                let (u, v) = (dx * cs + dy * sn, (dy * cs - dx * sn) / s.round);
                let a = if self.size == 0 {
                    s.profile(u.hypot(v) / r, r)
                } else {
                    // Average a few samples when the figure is made smaller.
                    let n = self.size as f32;
                    let fine = (n / (2. * r)).clamp(0.5, 24.);
                    let mut sum = 0.;
                    let m = (fine.ceil() as i32).clamp(1, 5);
                    for j in 0..m {
                        for i in 0..m {
                            let o = |i: i32| ((i as f32 + 0.5) / m as f32 - 0.5) * fine;
                            let px = (u / r + 1.) / 2. * n + o(i);
                            let py = (v / r + 1.) / 2. * n + o(j);
                            if px >= 0. && py >= 0. && px < n && py < n {
                                sum += self.a[py as usize * self.size + px as usize];
                            }
                        }
                    }
                    sum / (m * m) as f32
                };
                if a > 0. {
                    give(x, y, a);
                }
            }
        }
    }
}

fn color(v: &Value, key: &str) -> Option<Px> {
    v[key]
        .as_str()
        .and_then(hex)
        .map(|c| c.map(|v| v / FULL))
}

impl Canvas<'_> {
    fn size(&self) -> (usize, usize) {
        (self.sheet.w, self.sheet.h)
    }
    /// What can be seen at pixel `i`: the painting over the picture below.
    fn seen(&self, i: usize) -> Px {
        mix(self.under.px[i], self.sheet.px[i], self.sheet.a[i])
    }
    /// A copy of a part of the visible picture.
    fn copy(&self, a: &Area) -> Pic {
        let px = (0..a.w * a.h)
            .into_par_iter()
            .map(|i| self.seen((a.y + i / a.w) * self.sheet.w + a.x + i % a.w))
            .collect();
        Pic { w: a.w, h: a.h, px }
    }
    fn whole(&self) -> Pic {
        let (w, h) = self.size();
        Pic {
            w,
            h,
            px: (0..w * h).into_par_iter().map(|i| self.seen(i)).collect(),
        }
    }
    /// Lay colours over the area. `top` is given the index in the area and
    /// the position on the canvas.
    fn lay(&mut self, a: &Area, k: f32, top: impl Fn(usize, usize, usize) -> Px + Sync) {
        let w = self.sheet.w;
        self.sheet
            .px
            .par_chunks_mut(w)
            .zip(self.sheet.a.par_chunks_mut(w))
            .skip(a.y)
            .take(a.h)
            .enumerate()
            .for_each(|(y, (px, al))| {
                for x in 0..a.w {
                    let i = y * a.w + x;
                    let m = a.a[i] * k;
                    if m > 0. {
                        let c = unit(top(i, a.x + x, a.y + y));
                        Sheet::over(&mut px[a.x + x], &mut al[a.x + x], c, m);
                    }
                }
            });
    }
    /// The colour of the brush, mixed with what is below when it has a blend
    /// mode of its own.
    fn paint(&mut self, a: &Area, s: &Stroke, top: impl Fn(usize, usize, usize) -> Px + Sync) {
        let mode = Blend::named(s.v["mode"].as_str().unwrap_or("normal"));
        if mode == Blend::Normal {
            self.lay(a, s.k, top);
        } else {
            let below = self.copy(a);
            self.lay(a, s.k, |i, x, y| {
                blend_px(mode, unit(below.px[i]), unit(top(i, x, y)))
            });
        }
    }

    fn brush(&mut self, s: &Stroke) {
        let (w, h) = self.size();
        let jitter = ["hueJitter", "satJitter", "lightJitter", "mixJitter"]
            .map(|k| s.n(k, 0., 100., 0.) / 100.);
        let second = color(s.v, "color2").unwrap_or([1.; 3]);
        let dyed = jitter.iter().any(|j| *j > 0.);
        if !s.dabbed() || !dyed && s.v["mode"].as_str().is_some_and(|m| m != "normal") {
            if let Some(a) = s.mask(w, h) {
                self.paint(&a, s, |_, _, _| s.color);
            }
            return;
        }
        // Every dab in its own colour, each over the ones before.
        let tip = Tip::new(s.tip);
        for (at, r, turn, i) in s.dabs() {
            let rnd = |n: u32| hash(i as i32, n as i32, s.seed + 513) * 2. - 1.;
            let mut c = s.color;
            if dyed {
                c = mix(c, second, (rnd(1) * 0.5 + 0.5) * jitter[3]);
                let mut hsl = to_hsl(c);
                hsl[0] += rnd(2) * jitter[0] * 180.;
                hsl[1] = (hsl[1] + rnd(3) * jitter[1]).clamp(0., 1.);
                hsl[2] = (hsl[2] + rnd(4) * jitter[2] * 0.5).clamp(0., 1.);
                c = unit(from_hsl(hsl));
            }
            let (px, al) = (&mut self.sheet.px, &mut self.sheet.a);
            tip.press(s, at, r, turn, i, w, h, |x, y, a| {
                let j = y * w + x;
                Sheet::over(&mut px[j], &mut al[j], c, a * s.k);
            });
        }
    }

    /// Where the clone and healing brushes read, for a point of the stroke.
    fn source<'b>(&self, s: &'b Stroke) -> impl Fn(f32, f32) -> (f32, f32) + Sync + use<'b> {
        let (w, h) = self.size();
        let (wf, hf) = (w as f32, h as f32);
        let pair = |v: &Value| Some([v[0].as_f64()? as f32, v[1].as_f64()? as f32]);
        // The brushes name it "src", an outlined area that is dragged "to".
        let off = pair(&s.v["src"])
            .or_else(|| pair(&s.v["to"]))
            .unwrap_or([0., 0.]);
        let first = s.p.first().map_or([0., 0.], |p| p.0);
        let (sn, cs) = s.n("srcAngle", -180., 180., 0.).to_radians().sin_cos();
        let scale = s.n("srcScale", 10., 400., 100.) / 100.;
        let flip = if flag(s.v, "srcFlip") { -1. } else { 1. };
        // In perspective the way to the source is measured on a plane.
        let plane = s.v["plane"]
            .as_array()
            .filter(|l| l.len() == 4)
            .and_then(|l| {
                let mut q = [[0.; 2]; 4];
                for (q, p) in q.iter_mut().zip(l) {
                    let p = pair(p)?;
                    *q = [p[0] * wf, p[1] * hf];
                }
                let to = square_to(q)?;
                let back = invert(&to)?;
                let (a, b) = project(&back, first[0], first[1]);
                let (c, d) = project(&back, first[0] + off[0] * wf, first[1] + off[1] * hf);
                Some((to, back, c - a, d - b))
            });
        move |x, y| {
            if let Some((to, back, du, dv)) = &plane {
                let (u, v) = project(back, x, y);
                return project(to, u + du, v + dv);
            }
            let (dx, dy) = ((x - first[0]) * flip, y - first[1]);
            (
                first[0] + off[0] * wf + (dx * cs - dy * sn) / scale,
                first[1] + off[1] * hf + (dx * sn + dy * cs) / scale,
            )
        }
    }

    fn clone(&mut self, s: &Stroke, a: &Area, heal: bool) {
        let from = self.source(s);
        let all = if flag(s.v, "original") {
            self.base.clone()
        } else {
            self.whole()
        };
        let patch = Pic {
            w: a.w,
            h: a.h,
            px: (0..a.w * a.h)
                .into_par_iter()
                .map(|i| {
                    let (x, y) = from(
                        (a.x + i % a.w) as f32 + 0.5,
                        (a.y + i / a.w) as f32 + 0.5,
                    );
                    all.at(x, y)
                })
                .collect(),
        };
        let patch = if heal {
            repair::blend_in(&self.copy(a), &patch, &a.a)
        } else {
            patch
        };
        self.paint(a, s, |i, _, _| patch.px[i]);
    }

    /// Widen an area by `m` pixels on every side.
    fn around(&self, a: &Area, m: usize) -> Area {
        let (w, h) = self.size();
        let (x, y) = (a.x.saturating_sub(m), a.y.saturating_sub(m));
        let (r, b) = ((a.x + a.w + m).min(w), (a.y + a.h + m).min(h));
        let mut out = Area {
            x,
            y,
            w: r - x,
            h: b - y,
            a: vec![0.; (r - x) * (b - y)],
        };
        for row in 0..a.h {
            let to = (a.y - y + row) * out.w + a.x - x;
            out.a[to..to + a.w].copy_from_slice(&a.a[row * a.w..(row + 1) * a.w]);
        }
        out
    }

    /// Replace the area by what fits its surroundings.
    fn renew(&mut self, s: &Stroke, a: &Area) {
        let long = a.w.max(a.h);
        let wide = self.around(a, (long * 3 / 4).max((60. * s.u) as usize).max(24));
        let pic = self.copy(&wide);
        let hole: Vec<bool> = wide.a.iter().map(|m| *m > 0.02).collect();
        let done = repair::content(&pic, &hole, s.seed);
        self.lay(&wide, s.k, |i, _, _| done.px[i]);
    }

    /// The outlined area of the patch and move tools.
    fn outlined(&self, s: &Stroke) -> Option<Area> {
        let (w, h) = self.size();
        let soft = s.n("feather", 0., 100., 8.) * s.u;
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for ([x, y], _) in &s.p {
            b = [b[0].min(*x), b[1].min(*y), b[2].max(*x), b[3].max(*y)];
        }
        if s.p.len() < 3 {
            return None;
        }
        let m = soft * 2. + 2.;
        let mut a = Area::new(b[0] - m, b[1] - m, b[2] + m, b[3] + m, w, h)?;
        let path: Vec<zeno::Command> =
            s.p.iter()
                .enumerate()
                .map(|(i, (p, _))| {
                    let v = zeno::Vector::new(p[0] - a.x as f32, p[1] - a.y as f32);
                    if i == 0 {
                        zeno::Command::MoveTo(v)
                    } else {
                        zeno::Command::LineTo(v)
                    }
                })
                .chain([zeno::Command::Close])
                .collect();
        let (mask, at) = super::fill(&path, zeno::Fill::NonZero, a.w, a.h);
        let from = at.top.max(0) as usize * a.w;
        for (o, m) in a.a[from..].iter_mut().zip(&mask) {
            *o = f32::from(*m) / 255.;
        }
        if soft > 0.6 {
            let map = crate::fx::tools::Map {
                w: a.w,
                h: a.h,
                v: std::mem::take(&mut a.a),
            };
            a.a = map.blur(soft).v;
            a.a.iter_mut().for_each(|v| {
                if *v < 0.004 {
                    *v = 0.;
                }
            });
        }
        Some(a)
    }

    /// 移動: take a piece somewhere else and close the hole it leaves.
    fn shift(&mut self, s: &Stroke) {
        let Some(a) = self.outlined(s) else { return };
        let (w, h) = self.size();
        let piece = self.copy(&a);
        let n = |i: usize| s.v["to"][i].as_f64().unwrap_or(0.) as f32;
        let (dx, dy) = (
            (n(0) * w as f32).round() as i64,
            (n(1) * h as f32).round() as i64,
        );
        if !flag(s.v, "stay") {
            self.renew(s, &a);
        }
        // The piece at its new place, without what falls off the canvas.
        let (x, y) = (a.x as i64 + dx, a.y as i64 + dy);
        let Some(mut b) = Area::new(
            x as f32,
            y as f32,
            (x + a.w as i64) as f32,
            (y + a.h as i64) as f32,
            w,
            h,
        ) else {
            return;
        };
        let at = |i: usize, b: &Area| {
            let u = (b.x + i % b.w) as i64 - x;
            let v = (b.y + i / b.w) as i64 - y;
            (v * a.w as i64 + u) as usize
        };
        for i in 0..b.a.len() {
            b.a[i] = a.a[at(i, &b)];
        }
        let moved = Pic {
            w: b.w,
            h: b.h,
            px: (0..b.a.len()).map(|i| piece.px[at(i, &b)]).collect(),
        };
        let fit = repair::blend_in(&self.copy(&b), &moved, &b.a);
        self.lay(&b, s.k, |i, _, _| fit.px[i]);
    }

    /// Carry wet paint along the stroke: the finger, and the mixer brush that
    /// also gives colour of its own.
    fn drag(&mut self, s: &Stroke, mixer: bool) {
        let (w, h) = self.size();
        let Some(b) = s.reach() else { return };
        let Some(mut a) = Area::new(b[0], b[1], b[2], b[3], w, h) else {
            return;
        };
        let mut wet = self.copy(&a);
        let strength = s.n("amount", 0., 100., 60.) / 100.;
        let load = s.n("load", 0., 100., 50.) / 100.;
        let r = s.r;
        let side = (r.ceil() as usize) * 2 + 3;
        let step = (r * 0.18).max(0.8);
        let mut held = vec![[0.; 3]; side * side];
        let mut fresh = true;
        let mut left = 0.;
        let points: Vec<([f32; 2], f32)> = if s.p.len() == 1 {
            vec![s.p[0], s.p[0]]
        } else {
            s.p.clone()
        };
        for seg in points.windows(2) {
            let ((p, r0), (q, r1)) = (seg[0], seg[1]);
            let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
            let len = dx.hypot(dy);
            while left <= len {
                let t = if len > 0. { left / len } else { 0. };
                let (cx, cy) = (
                    p[0] + dx * t - a.x as f32,
                    p[1] + dy * t - a.y as f32,
                );
                let rad = lerp(r0, r1, t);
                let (x0, y0) = (cx - side as f32 / 2., cy - side as f32 / 2.);
                let (ox, oy) = (x0.round() as i64, y0.round() as i64);
                if fresh {
                    for (i, c) in held.iter_mut().enumerate() {
                        *c = if mixer || flag(s.v, "finger") {
                            s.color
                        } else {
                            wet.get(
                                (ox + (i % side) as i64) as isize,
                                (oy + (i / side) as i64) as isize,
                            )
                        };
                    }
                    fresh = false;
                }
                for j in 0..side {
                    let y = oy + j as i64;
                    if y < 0 || y >= a.h as i64 {
                        continue;
                    }
                    for i in 0..side {
                        let x = ox + i as i64;
                        if x < 0 || x >= a.w as i64 {
                            continue;
                        }
                        let d = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy);
                        let k = s.profile(d / rad, rad);
                        if k <= 0. {
                            continue;
                        }
                        let n = y as usize * a.w + x as usize;
                        let c = wet.px[n];
                        let own = &mut held[j * side + i];
                        if mixer {
                            // The brush takes up colour and gives its own.
                            *own = mix(*own, c, strength * 0.12);
                            *own = mix(*own, s.color, load * 0.04);
                            wet.px[n] = mix(c, *own, k * (0.25 + load * 0.5));
                        } else {
                            let out = mix(c, *own, strength * k);
                            wet.px[n] = out;
                            *own = mix(out, *own, strength);
                        }
                        a.a[n] = a.a[n].max((k * 4.).min(1.));
                    }
                }
                left += step;
            }
            left -= len;
        }
        self.lay(&a, s.k, |i, _, _| wet.px[i]);
    }

    /// Red or shining pupils inside the drawn circle become dark.
    fn eye(&mut self, s: &Stroke, pet: bool) {
        let (w, h) = self.size();
        let Some(mut a) = s.line(w, h) else { return };
        let pic = self.copy(&a);
        let dark = s.n("darken", 0., 100., 60.) / 100.;
        let amount = s.n("amount", 0., 100., 60.) / 100.;
        let mask: Vec<f32> = pic
            .px
            .par_iter()
            .zip(&a.a)
            .map(|(c, m)| {
                if *m <= 0. {
                    return 0.;
                }
                let hot = if pet {
                    // Animal eyes shine white, green or yellow.
                    let edge = 0.75 - 0.6 * amount;
                    smooth(edge, edge + 0.2, luma(*c).max(c[1]))
                } else {
                    let red = c[0] - c[1].max(c[2]);
                    let edge = 0.3 - 0.26 * amount;
                    smooth(edge, edge + 0.1, red / c[0].max(0.05))
                };
                hot * m
            })
            .collect();
        let map = crate::fx::tools::Map {
            w: a.w,
            h: a.h,
            v: mask,
        };
        a.a = map.blur((s.r * 0.06).max(0.6)).v;
        self.lay(&a, s.k, |i, _, _| {
            let c = pic.px[i];
            if pet {
                [luma(c).powf(2.) * 0.12 * (1. - dark) + 0.02; 3]
            } else {
                let g = (c[1] + c[2]) * 0.5 * (1. - dark * 0.8);
                [g, g, g]
            }
        });
        if pet && flag(s.v, "catch") {
            // A small light, up and to the left.
            let (x, y) = (s.p[0].0[0] - s.r * 0.22, s.p[0].0[1] - s.r * 0.25);
            let r = (s.r * 0.13).max(0.8);
            a.each(|px, py| (r - (px - x).hypot(py - y) + 0.5).clamp(0., 1.));
            self.lay(&a, s.k * 0.9, |_, _, _| [0.95; 3]);
        }
    }

    fn stroke(&mut self, v: &Value) -> Result<()> {
        let (w, h) = self.size();
        let s = Stroke::new(v, w, h);
        if s.p.is_empty() {
            return Ok(());
        }
        let tool = v["tool"].as_str().unwrap_or("brush");
        match tool {
            "brush" => self.brush(&s),
            "patch" => {
                if let Some(a) = self.outlined(&s) {
                    self.clone(&s, &a, true);
                }
            }
            "fill" => {
                if let Some(a) = self.outlined(&s) {
                    self.renew(&s, &a);
                }
            }
            "move" => self.shift(&s),
            "smudge" => self.drag(&s, false),
            "mixer" => self.drag(&s, true),
            "redeye" => self.eye(&s, false),
            "peteye" => self.eye(&s, true),
            "bucket" => {
                let all = self.whole();
                let data = all.px.iter().flatten().map(|v| v * FULL).collect();
                let Some(img) = Work::from_raw(w as u32, h as u32, data) else {
                    return Ok(());
                };
                let p = s.p[0].0;
                let m = selection::wand(
                    &img,
                    &json!({"seed": [p[0] / w as f32, p[1] / h as f32],
                        "tolerance": v["tolerance"], "contiguous": v["contiguous"]}),
                )?;
                let a = Area {
                    x: 0,
                    y: 0,
                    w,
                    h,
                    a: m,
                };
                let ink = Ink::new(
                    if v["ink"].is_object() { &v["ink"] } else { v },
                    (w as f32 / 2., h as f32 / 2.),
                    (w as f32, h as f32),
                    (0., 1.),
                    self.short,
                );
                self.paint(&a, &s, |_, x, y| ink.at(x as f32 + 0.5, y as f32 + 0.5).0);
            }
            "gradient" => {
                let (p, q) = (s.p[0].0, s.p[s.p.len() - 1].0);
                let len = (q[0] - p[0]).hypot(q[1] - p[1]).max(1.);
                let kind = v["ink"]["type"].as_str().unwrap_or("linear");
                let way = (q[1] - p[1]).atan2(q[0] - p[0]);
                let mut ink = v["ink"].clone();
                if !ink.is_object() {
                    ink = json!({"color": v["color"], "color2": v["color2"]});
                }
                ink["type"] = json!(kind);
                ink["angle"] = json!(way.to_degrees());
                ink["scale"] = json!(100);
                // A box that makes the gradient exactly as long as the line.
                let (mid, size) = if kind == "linear" {
                    let d = (way.cos().abs(), way.sin().abs());
                    let side = len / (d.0 + d.1);
                    (
                        ((p[0] + q[0]) / 2., (p[1] + q[1]) / 2.),
                        (side, side),
                    )
                } else if kind == "reflected" {
                    let side = 2. * len / (way.cos().abs() + way.sin().abs());
                    ((p[0], p[1]), (side, side))
                } else {
                    ((p[0], p[1]), (2. * len, 2. * len))
                };
                let ink = Ink::new(&ink, mid, size, (0., 1.), self.short);
                let mut a = Area {
                    x: 0,
                    y: 0,
                    w,
                    h,
                    a: vec![0.; w * h],
                };
                a.each(|x, y| ink.at(x, y).1);
                self.paint(&a, &s, |_, x, y| ink.at(x as f32 + 0.5, y as f32 + 0.5).0);
            }
            _ => {
                let Some(mut a) = s.mask(w, h) else {
                    return Ok(());
                };
                self.touch(tool, &s, &mut a);
            }
        }
        Ok(())
    }

    /// The tools that work on whatever their brush passes over.
    fn touch(&mut self, tool: &str, s: &Stroke, a: &mut Area) {
        let v = s.v;
        let amount = s.n("amount", 0., 100., 50.) / 100.;
        match tool {
            "pencil" => {
                a.a.iter_mut().for_each(|m| *m = f32::from(*m >= 0.5));
                self.paint(a, s, |_, _, _| s.color);
            }
            "erase" => {
                let w = self.sheet.w;
                for y in 0..a.h {
                    for x in 0..a.w {
                        self.sheet.a[(a.y + y) * w + a.x + x] *= 1. - a.a[y * a.w + x] * s.k;
                    }
                }
            }
            "clone" => self.clone(s, a, false),
            "heal" => self.clone(s, a, true),
            "spot" => self.renew(s, a),
            "pattern" => {
                let (w, h) = self.size();
                let mut ink = if v["ink"].is_object() {
                    v["ink"].clone()
                } else {
                    json!({"color": v["color"], "color2": v["color2"]})
                };
                ink["type"] = json!("pattern");
                let ink = Ink::new(
                    &ink,
                    (0., 0.),
                    (w as f32, h as f32),
                    (0., 1.),
                    self.short,
                );
                a.a.iter_mut().enumerate().for_each(|(i, m)| {
                    let (x, y) = ((a.x + i % a.w) as f32, (a.y + i / a.w) as f32);
                    *m *= ink.at(x + 0.5, y + 0.5).1;
                });
                self.paint(a, s, |_, x, y| ink.at(x as f32 + 0.5, y as f32 + 0.5).0);
            }
            "blur" | "sharpen" => {
                let sigma = if tool == "blur" {
                    (0.5 + amount * 14.) * s.u
                } else {
                    1.4 * s.u.max(0.4)
                };
                let wide = self.around(a, (sigma * 3.) as usize + 2);
                let pic = self.copy(&wide);
                let soft = pic.blur(sigma);
                self.lay(&wide, s.k, |i, _, _| {
                    if tool == "blur" {
                        soft.px[i]
                    } else {
                        let (c, b) = (pic.px[i], soft.px[i]);
                        [0, 1, 2].map(|k| c[k] + (c[k] - b[k]) * amount * 3.)
                    }
                });
            }
            "dodge" | "burn" => {
                let pic = self.copy(a);
                let range = v["range"].as_str().unwrap_or("mid").to_owned();
                self.lay(a, s.k, |i, _, _| {
                    let c = pic.px[i];
                    let l = luma(c).clamp(0., 1.);
                    let w = match range.as_str() {
                        "shadows" => (1. - l) * (1. - l),
                        "highlights" => l * l,
                        _ => 1. - (2. * l - 1.).powi(2),
                    } * amount;
                    if tool == "dodge" {
                        // Towards white without losing the colour.
                        let k = 1. + w * 0.9;
                        c.map(|v| 1. - (1. - (v * k).min(1.)) * (1. - w * 0.12))
                    } else {
                        c.map(|v| v * (1. - w * 0.6))
                    }
                });
            }
            "sponge" => {
                let pic = self.copy(a);
                let k = if flag(v, "less") {
                    1. - amount
                } else {
                    1. + amount * 1.4
                };
                self.lay(a, s.k, |i, _, _| {
                    let c = pic.px[i];
                    let l = luma(c);
                    c.map(|v| l + (v - l) * k)
                });
            }
            "replace" => {
                let pic = self.copy(a);
                let p = s.p[0].0;
                let goal = pic.at(p[0] - a.x as f32, p[1] - a.y as f32);
                let tol = s.n("tolerance", 0., 100., 30.) / 100.;
                let mode = Blend::named(v["mode"].as_str().unwrap_or("color"));
                for (m, c) in a.a.iter_mut().zip(&pic.px) {
                    // Hue and saturation decide, brightness less.
                    let d = [0, 1, 2].map(|k| c[k] - goal[k]);
                    let l = luma(d);
                    let far = (d.iter().map(|v| (v - l * 0.7).powi(2)).sum::<f32>()).sqrt();
                    let edge = 0.03 + tol * 0.7;
                    *m *= 1. - smooth(edge * 0.6, edge, far);
                }
                self.lay(a, s.k, |i, _, _| {
                    blend_px(mode, unit(pic.px[i]), s.color)
                });
            }
            "history" => {
                let base = self.base;
                self.paint(a, s, |_, x, y| base.px[y * base.w + x]);
            }
            "art" => {
                let wide = self.around(a, (s.r * 0.6) as usize + 2);
                let part = Pic {
                    w: wide.w,
                    h: wide.h,
                    px: (0..wide.a.len())
                        .map(|i| {
                            self.base.px
                                [(wide.y + i / wide.w) * self.base.w + wide.x + i % wide.w]
                        })
                        .collect(),
                };
                let done = crate::fx::tools::paint(&part, (s.r * 0.35).clamp(1., 60.), 0.7);
                self.paint(&wide, s, |i, _, _| done.px[i]);
            }
            _ => {}
        }
    }
}

/// Whether a stroke needs the picture below, so that its result changes with
/// that picture.
fn reads(s: &Value) -> bool {
    let plain = matches!(
        s["tool"].as_str(),
        None | Some("brush" | "pencil" | "erase" | "pattern" | "gradient")
    );
    !plain || !matches!(s["mode"].as_str(), None | Some("normal"))
}

struct Kept {
    key: u64,
    /// How many strokes the sheet holds, and a fingerprint of them.
    count: usize,
    strokes: u64,
    sheet: Arc<Sheet>,
}
static KEPT: Mutex<Vec<Kept>> = Mutex::new(Vec::new());

fn finger(v: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// Carry out the strokes of a painting layer over `under`. `print` and
/// `base_print` identify the two pictures.
pub(crate) fn draw(
    v: &Value,
    under: &Pic,
    base: &Pic,
    print: u64,
    base_print: u64,
) -> Result<Arc<Sheet>> {
    let strokes: Vec<&Value> = v["strokes"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_STROKES)
        .collect();
    let (w, h) = (under.w, under.h);
    let key = if strokes.iter().any(|s| reads(s)) {
        finger((w, h, print, base_print))
    } else {
        finger((w, h))
    };
    // The fingerprint after every stroke, to find what is already painted.
    let mut marks = vec![0u64];
    for s in &strokes {
        marks.push(finger((marks[marks.len() - 1], s.to_string())));
    }
    let start = KEPT
        .lock()
        .unwrap()
        .iter()
        .filter(|k| {
            k.key == key && k.count <= strokes.len() && marks[k.count] == k.strokes && k.count > 0
        })
        .max_by_key(|k| k.count)
        .map(|k| (k.count, k.sheet.clone()));
    if let Some((n, sheet)) = &start
        && *n == strokes.len()
    {
        return Ok(sheet.clone());
    }
    let (from, sheet) = start.map_or_else(
        || (0, Sheet::new(w, h)),
        |(n, s)| {
            (
                n,
                Sheet {
                    w,
                    h,
                    px: s.px.clone(),
                    a: s.a.clone(),
                },
            )
        },
    );
    let mut canvas = Canvas {
        sheet,
        under,
        base,
        short: w.min(h) as f32,
    };
    for s in &strokes[from..] {
        if !flag(s, "hidden") {
            canvas.stroke(s)?;
        }
    }
    let sheet = Arc::new(canvas.sheet);
    let mut kept = KEPT.lock().unwrap();
    // The state before the stroke just drawn is worth keeping only once.
    kept.retain(|k| !(k.key == key && k.count == from && k.strokes == marks[from]));
    kept.push(Kept {
        key,
        count: strokes.len(),
        strokes: marks[strokes.len()],
        sheet: sheet.clone(),
    });
    let size = |k: &[Kept]| k.iter().map(|k| k.sheet.a.len() * 16).sum::<usize>();
    while kept.len() > 1 && (kept.len() > 12 || size(&kept) > 768 << 20) {
        kept.remove(0);
    }
    Ok(sheet)
}

pub(crate) fn valid(v: &Value) -> bool {
    let num = |x: &Value, lo: f64, hi: f64| x.as_f64().is_some_and(|n| (lo..=hi).contains(&n));
    let point = |x: &Value, lo: usize, hi: usize| {
        x.as_array().is_some_and(|p| {
            (lo..=hi).contains(&p.len()) && p.iter().all(|n| num(n, -5., 6.))
        })
    };
    let stroke = |o: &serde_json::Map<String, Value>| {
        o.iter().all(|(k, x)| match k.as_str() {
            "tool" => x.as_str().is_some_and(|t| TOOLS.contains(&t)),
            "tip" => x.as_str().is_some_and(|t| TIPS.contains(&t)),
            "p" => x
                .as_array()
                .is_some_and(|l| l.len() <= MAX_POINTS && l.iter().all(|p| point(p, 2, 3))),
            "size" => num(x, 0.0005, 2.),
            "hard" | "opacity" | "flow" | "amount" | "load" | "tolerance" | "darken"
            | "feather" | "sizeJitter" | "angleJitter" | "hueJitter" | "satJitter"
            | "lightJitter" | "mixJitter" => num(x, 0., 100.),
            "round" => num(x, 5., 100.),
            "angle" | "srcAngle" => num(x, -180., 180.),
            "srcScale" => num(x, 10., 400.),
            "spacing" => num(x, 0., 500.),
            "scatter" => num(x, 0., 400.),
            "seed" => num(x, 0., 1e6),
            "color" | "color2" => x.as_str().and_then(hex).is_some(),
            "src" | "to" => point(x, 2, 2),
            "plane" => x
                .as_array()
                .is_some_and(|l| l.len() == 4 && l.iter().all(|p| point(p, 2, 2))),
            "ink" => super::valid_ink(x),
            "mode" => x
                .as_str()
                .is_some_and(|b| crate::fx::blends().iter().any(|m| m == b)),
            "range" => matches!(x.as_str(), Some("shadows" | "mid" | "highlights")),
            "press" | "follow" | "original" | "stay" | "finger" | "catch" | "less"
            | "contiguous" | "srcFlip" | "hidden" => x.is_boolean(),
            _ => false,
        })
    };
    v.as_object().is_some_and(|o| {
        o.iter().all(|(k, x)| {
            k == "strokes"
                && x.as_array().is_some_and(|l| {
                    l.len() <= MAX_STROKES && l.iter().all(|s| s.as_object().is_some_and(stroke))
                })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(w: usize, h: usize) -> Pic {
        Pic {
            w,
            h,
            px: (0..w * h)
                .map(|i| {
                    let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
                    let c = 0.35 + 0.2 * ((x * 40.).sin() * (y * 30.).cos());
                    [c + x * 0.2, c, 0.3 + y * 0.3]
                })
                .collect(),
        }
    }
    fn run(strokes: Value, w: usize, h: usize) -> (Pic, Arc<Sheet>) {
        let v = json!({ "strokes": strokes });
        assert!(valid(&v), "{v}");
        let p = scene(w, h);
        let s = draw(&v, &p, &p, (w * h) as u64, 7).unwrap();
        (p, s)
    }
    fn at(s: &Sheet, x: f32, y: f32) -> (Px, f32) {
        let i = (y * s.h as f32) as usize * s.w + (x * s.w as f32) as usize;
        (s.px[i], s.a[i])
    }

    #[test]
    fn every_tool_marks_the_layer() {
        for tool in TOOLS {
            if matches!(tool, "erase" | "redeye" | "peteye") {
                continue;
            }
            let p = json!([[0.3, 0.3], [0.6, 0.35], [0.62, 0.6], [0.35, 0.62]]);
            let (_, s) = run(
                json!([{"tool": tool, "p": p, "size": 0.15, "color": "#ff2000",
                    "src": [0.2, 0.1], "to": [0.15, 0.1], "amount": 80}]),
                160,
                120,
            );
            let sum: f32 = s.a.iter().sum();
            assert!(sum > 60., "{tool}: {sum}");
            assert!(s.px.iter().flatten().all(|v| v.is_finite()), "{tool}");
        }
    }

    #[test]
    fn a_stroke_looks_the_same_at_every_size() {
        let s = json!([{"tool": "brush", "p": [[0.2, 0.5], [0.8, 0.5]], "size": 0.2,
            "color": "#ffffff", "hard": 50}]);
        let (_, small) = run(s.clone(), 200, 150);
        let (_, large) = run(s, 800, 600);
        for y in [0.42, 0.45, 0.5, 0.56] {
            let (a, b) = (at(&small, 0.5, y).1, at(&large, 0.5, y).1);
            assert!((a - b).abs() < 0.12, "{y}: {a} {b}");
        }
    }

    #[test]
    fn dabs_can_differ_in_hue() {
        let mut v = json!({"tool": "brush", "p": [[0.1, 0.5], [0.9, 0.5]], "size": 0.2,
            "color": "#e02020", "spacing": 60});
        let greens = |v: &Value| {
            let (_, s) = run(json!([v]), 200, 100);
            let greens = [0.1, 0.3, 0.5, 0.7, 0.9].map(|x| at(&s, x, 0.5).0[1]);
            greens.iter().copied().fold(0., f32::max) - greens.iter().copied().fold(1., f32::min)
        };
        assert!(greens(&v) < 0.02);
        v["hueJitter"] = json!(80);
        assert!(greens(&v) > 0.2);
    }

    #[test]
    fn the_eraser_uncovers_and_strokes_are_reused() {
        let one = json!({"tool": "brush", "p": [[0.5, 0.5]], "size": 0.5, "color": "#00ff00"});
        let (_, a) = run(json!([one]), 120, 100);
        assert!(at(&a, 0.5, 0.5).1 > 0.99);
        let (_, b) = run(
            json!([one, {"tool": "erase", "p": [[0.5, 0.5]], "size": 0.2}]),
            120,
            100,
        );
        assert!(at(&b, 0.5, 0.5).1 < 0.01);
        assert!(at(&b, 0.5, 0.35).1 > 0.9);
    }

    #[test]
    fn cloning_copies_from_the_offset() {
        let (p, s) = run(
            json!([{"tool": "clone", "p": [[0.5, 0.5]], "size": 0.2, "src": [-0.25, 0.0]}]),
            200,
            160,
        );
        let (c, a) = at(&s, 0.5, 0.5);
        let from = p.px[80 * 200 + 50];
        assert!(a > 0.99 && (c[0] - from[0]).abs() < 0.02, "{c:?} {from:?}");
    }

    #[test]
    fn a_patch_reads_where_the_area_was_dragged() {
        let patched = |to: [f64; 2]| {
            let p = json!([[0.3, 0.3], [0.5, 0.3], [0.5, 0.6], [0.3, 0.6]]);
            run(json!([{"tool": "patch", "p": p, "to": to}]), 200, 160)
        };
        let far = |(p, s): (Pic, Arc<Sheet>)| {
            let d = p.px.iter().zip(&s.px).zip(&s.a);
            d.map(|((p, s), a)| (p[0] - s[0]).abs() * a).sum::<f32>()
        };
        let (still, moved) = (far(patched([0., 0.])), far(patched([0.3, 0.2])));
        assert!(moved > 20. * still + 1., "{still} {moved}");
    }

    #[test]
    fn red_pupils_turn_dark() {
        let mut p = scene(120, 100);
        for y in 45..55 {
            for x in 55..65 {
                p.px[y * 120 + x] = [0.8, 0.15, 0.15];
            }
        }
        let v = json!({"strokes": [{"tool": "redeye", "p": [[0.5, 0.5]], "size": 0.2}]});
        let s = draw(&v, &p, &p, 1, 1).unwrap();
        let (c, a) = at(&s, 0.5, 0.5);
        assert!(a > 0.8 && c[0] < 0.2, "{c:?} {a}");
    }
}
