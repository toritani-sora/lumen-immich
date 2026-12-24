//! Reshaping the picture: pushing it with a brush, pulling it at pins,
//! straightening planes, and moving the features of a face.
//!
//! Brush, pins and faces make one field that says, for every place of the
//! result, where in the picture its colour comes from. The field is computed
//! on a grid of fixed size, so a preview and the export bend alike.
use super::{
    repair,
    warp::{Place, Warp, drape, invert, pins, project, square_to},
};
use crate::{
    fx::tools::{Pic, lerp, smooth},
    settings::number,
};
use rayon::prelude::*;
use serde_json::Value;
use std::{
    hash::{Hash, Hasher},
    sync::{Arc, Mutex},
};

pub const TYPES: [&str; 4] = ["liquify", "puppet", "perspective", "free"];
pub const BRUSHES: [&str; 9] = [
    "push", "twirl", "untwirl", "pucker", "bloat", "smooth", "restore", "freeze", "thaw",
];
/// The sliders of a face, each from -100 to 100.
pub const FACE: [&str; 18] = [
    "eyeSize",
    "eyeWidth",
    "eyeHeight",
    "eyeTilt",
    "eyeDistance",
    "noseWidth",
    "noseHeight",
    "smile",
    "upperLip",
    "lowerLip",
    "mouthWidth",
    "mouthHeight",
    "mouthMove",
    "forehead",
    "chin",
    "jaw",
    "faceWidth",
    "cheek",
];
const LONG: usize = 640;
const MAX_STROKES: usize = 400;

/// Where the colour of each grid node comes from, as a way to go in cells.
#[derive(Clone)]
struct Field {
    w: usize,
    h: usize,
    d: Vec<[f32; 2]>,
    /// Places the brushes leave alone.
    hold: Vec<f32>,
}
impl Field {
    fn new(w: usize, h: usize) -> Self {
        let long = w.max(h) as f32;
        let n = |v: usize| ((v as f32 / long * LONG as f32).round() as usize).max(4);
        let (w, h) = (n(w), n(h));
        Self {
            w,
            h,
            d: vec![[0.; 2]; w * h],
            hold: vec![0.; w * h],
        }
    }
    fn get(&self, x: isize, y: isize) -> [f32; 2] {
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let y = y.clamp(0, self.h as isize - 1) as usize;
        self.d[y * self.w + x]
    }
    /// The way at a point given in cells, without corners between the cells.
    fn at(&self, x: f32, y: f32) -> [f32; 2] {
        let (x, y) = (x - 0.5, y - 0.5);
        let (cx, cy) = (x.round(), y.round());
        let k = |t: f32| {
            [
                0.5 * (0.5 - t).powi(2),
                0.75 - t * t,
                0.5 * (0.5 + t).powi(2),
            ]
        };
        let (kx, ky) = (k(x - cx), k(y - cy));
        let mut out = [0.; 2];
        for (j, wy) in ky.iter().enumerate() {
            for (i, wx) in kx.iter().enumerate() {
                let d = self.get(cx as isize + i as isize - 1, cy as isize + j as isize - 1);
                out[0] += d[0] * wx * wy;
                out[1] += d[1] * wx * wy;
            }
        }
        out
    }
    fn flat(&self, x: f32, y: f32) -> [f32; 2] {
        let (x, y) = (x - 0.5, y - 0.5);
        let (fx, fy) = (x.floor(), y.floor());
        let (tx, ty) = (x - fx, y - fy);
        let (ix, iy) = (fx as isize, fy as isize);
        let (a, b) = (self.get(ix, iy), self.get(ix + 1, iy));
        let (c, d) = (self.get(ix, iy + 1), self.get(ix + 1, iy + 1));
        [0, 1].map(|k| lerp(lerp(a[k], b[k], tx), lerp(c[k], d[k], tx), ty))
    }
    /// Give the nodes around a point a new way.
    fn around(
        &mut self,
        [cx, cy]: [f32; 2],
        r: f32,
        f: impl Fn(&Self, usize, f32, f32, f32) -> [f32; 2] + Sync,
    ) {
        let range = |c: f32, n: usize| {
            let lo = (c - r).floor().clamp(0., n as f32) as usize;
            let hi = (c + r).ceil().clamp(0., n as f32) as usize;
            (lo, hi)
        };
        let ((x0, x1), (y0, y1)) = (range(cx, self.w), range(cy, self.h));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let wide = x1 - x0;
        let new: Vec<[f32; 2]> = (0..wide * (y1 - y0))
            .into_par_iter()
            .with_min_len(2048)
            .map(|i| {
                let (x, y) = (x0 + i % wide, y0 + i / wide);
                let j = y * self.w + x;
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let q = (dx * dx + dy * dy) / (r * r);
                if q >= 1. {
                    return self.d[j];
                }
                f(self, j, dx, dy, (1. - q) * (1. - q) * (1. - self.hold[j]))
            })
            .collect();
        for (i, d) in new.into_iter().enumerate() {
            self.d[(y0 + i / wide) * self.w + x0 + i % wide] = d;
        }
    }

    fn stroke(&mut self, s: &Value) {
        let (wf, hf) = (self.w as f32, self.h as f32);
        let r = (number(s, "size", 0.005, 2., 0.15) as f32 * wf.min(hf) / 2.).max(1.5);
        let k = number(s, "strength", 0., 100., 50.) as f32 / 100.;
        let p: Vec<[f32; 2]> = s["p"]
            .as_array()
            .into_iter()
            .flatten()
            .take(4000)
            .filter_map(|p| Some([p[0].as_f64()? as f32 * wf, p[1].as_f64()? as f32 * hf]))
            .collect();
        let tool = s["tool"].as_str().unwrap_or("push");
        // The points between which the brush works.
        let step = if tool == "push" { r * 0.08 } else { r * 0.25 }.max(0.7);
        let mut dabs: Vec<([f32; 2], [f32; 2])> = Vec::new();
        if let Some(first) = p.first()
            && tool != "push"
        {
            dabs.push((*first, [0.; 2]));
        }
        for q in p.windows(2) {
            let (dx, dy) = (q[1][0] - q[0][0], q[1][1] - q[0][1]);
            let n = (dx.hypot(dy) / step).ceil().max(1.);
            for i in 1..=(n as usize).min(2000) {
                let t = i as f32 / n;
                dabs.push(([q[0][0] + dx * t, q[0][1] + dy * t], [dx / n, dy / n]));
            }
        }
        for (c, m) in dabs {
            let own = |f: &Self, j: usize| f.d[j];
            // `src` is the place, seen from the middle, that moves here.
            let from = |f: &Self, dx: f32, dy: f32, src: [f32; 2]| {
                let d = f.flat(c[0] + src[0], c[1] + src[1]);
                [src[0] - dx + d[0], src[1] - dy + d[1]]
            };
            match tool {
                "push" => self.around(c, r, |f, _, dx, dy, w| {
                    let w = w * (0.2 + k * 0.8);
                    from(f, dx, dy, [dx - m[0] * w, dy - m[1] * w])
                }),
                "twirl" | "untwirl" => {
                    let turn = if tool == "twirl" { -k } else { k } * 0.14;
                    self.around(c, r, |f, _, dx, dy, w| {
                        let (sn, cs) = (turn * w).sin_cos();
                        from(f, dx, dy, [dx * cs - dy * sn, dx * sn + dy * cs])
                    });
                }
                "pucker" | "bloat" => {
                    let grow = if tool == "pucker" { k } else { -k } * 0.08;
                    self.around(c, r, |f, _, dx, dy, w| {
                        let g = 1. + grow * w;
                        from(f, dx, dy, [dx * g, dy * g])
                    });
                }
                "restore" => self.around(c, r, |f, j, _, _, w| {
                    own(f, j).map(|v| v * (1. - w * (0.05 + k * 0.5)))
                }),
                "smooth" => self.around(c, r, |f, j, _, _, w| {
                    let (x, y) = ((j % f.w) as isize, (j / f.w) as isize);
                    let mut mean = [0.; 2];
                    for (a, b) in [(-2, 0), (2, 0), (0, -2), (0, 2)] {
                        let d = f.get(x + a, y + b);
                        mean = [mean[0] + d[0] / 4., mean[1] + d[1] / 4.];
                    }
                    let d = own(f, j);
                    [0, 1].map(|i| lerp(d[i], mean[i], w * (0.2 + k * 0.8)))
                }),
                _ => {
                    let goal = f32::from(tool == "freeze");
                    let (w, rr) = (self.w, r * r);
                    let lo = |v: f32| (v - r).max(0.) as usize;
                    for y in lo(c[1])..((c[1] + r).max(0.) as usize + 1).min(self.h) {
                        for x in lo(c[0])..((c[0] + r).max(0.) as usize + 1).min(w) {
                            let (dx, dy) = (x as f32 + 0.5 - c[0], y as f32 + 0.5 - c[1]);
                            let q = (dx * dx + dy * dy) / rr;
                            let hold = &mut self.hold[y * w + x];
                            *hold = lerp(*hold, goal, 1. - smooth(0.6, 1., q));
                        }
                    }
                }
            }
        }
    }

    /// Add what the sliders of a face do.
    fn face(&mut self, v: &Value) {
        let Some(face) = Face::new(v, self.w as f32, self.h as f32) else {
            return;
        };
        let old = self.clone();
        let w = self.w;
        self.d.par_iter_mut().enumerate().for_each(|(i, d)| {
            let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
            if let Some((sx, sy)) = face.from(x, y) {
                let b = old.flat(sx, sy);
                *d = [sx - x + b[0], sy - y + b[1]];
            }
        });
    }
}

/// A face on the grid. Its own coordinates have the middle at 0, half the
/// width as unit, and y down along the nose.
struct Face {
    mid: [f32; 2],
    unit: f32,
    tall: f32,
    turn: (f32, f32),
    k: [f32; FACE.len()],
    eyes: [[f32; 2]; 2],
    nose: [f32; 2],
    mouth: [f32; 2],
    /// Half the mouth's width.
    lips: f32,
}
impl Face {
    fn new(v: &Value, w: f32, h: f32) -> Option<Self> {
        let k = FACE.map(|k| number(v, k, -100., 100., 0.) as f32 / 100.);
        if k.iter().all(|k| *k == 0.) {
            return None;
        }
        let n = |k: &str, def: f64| number(v, k, -1., 3., def) as f32;
        let mid = [n("x", 0.5) * w, n("y", 0.5) * h];
        let unit = (n("w", 0.3) * w / 2.).max(1.);
        let tall = (n("h", 0.4) * h / 2.).max(1.) / unit;
        let turn = (number(v, "angle", -180., 180., 0.) as f32)
            .to_radians()
            .sin_cos();
        // Found or hand-set features, else those of an average face.
        let point = |key: &str, x: f32, y: f32| -> [f32; 2] {
            let p = &v["points"][key];
            match (p[0].as_f64(), p[1].as_f64()) {
                (Some(px), Some(py)) => {
                    let (dx, dy) = (px as f32 * w - mid[0], py as f32 * h - mid[1]);
                    [
                        (dx * turn.1 + dy * turn.0) / unit,
                        (dy * turn.1 - dx * turn.0) / unit,
                    ]
                }
                _ => [x, y * tall],
            }
        };
        let (a, b) = (point("mouthL", -0.33, 0.48), point("mouthR", 0.33, 0.48));
        Some(Self {
            mid,
            unit,
            tall,
            turn,
            k,
            eyes: [point("eyeL", -0.42, -0.13), point("eyeR", 0.42, -0.13)],
            nose: point("nose", 0., 0.18),
            mouth: [(a[0] + b[0]) / 2., (a[1] + b[1]) / 2.],
            lips: ((b[0] - a[0]).abs() / 2.).max(0.1),
        })
    }
    /// The place on the grid whose colour is shown at (x, y).
    fn from(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let (sn, cs) = self.turn;
        let (dx, dy) = ((x - self.mid[0]) / self.unit, (y - self.mid[1]) / self.unit);
        let (u, v) = (dx * cs + dy * sn, dy * cs - dx * sn);
        if u.abs() > 2.2 || v.abs() > 2.2 * self.tall {
            return None;
        }
        // Full in the middle of an oval, nothing at its edge.
        let oval = |p: [f32; 2], a: f32, b: f32| {
            let q = ((u - p[0]) / a).powi(2) + ((v - p[1]) / b).powi(2);
            if q < 1. { (1. - q) * (1. - q) } else { 0. }
        };
        let [
            eye_size,
            eye_width,
            eye_height,
            eye_tilt,
            eye_distance,
            nose_width,
            nose_height,
            smile,
            upper,
            lower,
            mouth_width,
            mouth_height,
            mouth_move,
            forehead,
            chin,
            jaw,
            face_width,
            cheek,
        ] = self.k;
        let (mut mu, mut mv) = (0., 0.);
        for (side, e) in [(-1., self.eyes[0]), (1., self.eyes[1])] {
            let f = oval(e, 0.42, 0.34);
            if f > 0. {
                let (a, b) = (u - e[0], v - e[1]);
                mu -= a * f * (eye_size * 0.32 + eye_width * 0.3);
                mv -= b * f * (eye_size * 0.32 + eye_height * 0.42);
                // The outer corner goes up.
                let t = eye_tilt * 0.35 * side * f;
                mu -= b * t;
                mv += a * t;
                mu -= side * eye_distance * 0.12 * f;
            }
        }
        let n = [self.nose[0], self.nose[1] - 0.1];
        let f = oval(n, 0.42, 0.5);
        mu -= (u - n[0]) * f * nose_width * 0.45;
        let f = oval([n[0], n[1] + 0.05], 0.45, 0.5);
        mv += nose_height * 0.12 * f;
        let m = self.mouth;
        let f = oval(m, self.lips * 2.1, 0.42);
        if f > 0. {
            let (a, b) = (u - m[0], v - m[1]);
            mu -= a * f * mouth_width * 0.35;
            mv -= b * f * mouth_height * 0.5;
            mv += mouth_move * 0.12 * f;
            // Corners up, the middle a little down.
            let bow = (a / self.lips).powi(2).min(1.6);
            mv += smile * 0.13 * (bow - 0.25) * f;
            mu -= a * f * smile.max(0.) * 0.12;
            let near = (-(b / 0.12).powi(2)).exp() * f;
            if b < 0. {
                mv -= b * near * upper * 0.9;
            } else {
                mv -= b * near * lower * 0.9;
            }
        }
        let t = self.tall;
        let wide = 1. - smooth(1., 2.1, u.abs());
        // The outline: from the ears down, and as a whole.
        let low = smooth(0., 0.75 * t, v) * (1. - smooth(1.05 * t, 1.6 * t, v));
        let inner = smooth(0.15, 0.8, u.abs());
        mu -= u * jaw * 0.2 * low * wide * inner;
        let all = 1. - smooth(1., 2., (v / t).abs());
        mu -= u * face_width * 0.18 * all * wide;
        let side = oval([0., 0.15 * t], 1.7, 0.6 * t);
        mu -= u * cheek * 0.2 * side * inner;
        mv -= (v - 0.6 * t).max(0.)
            * chin
            * 0.35
            * (1. - smooth(1., 1.6, v / t))
            * (1. - smooth(0.6, 1.5, u.abs()));
        mv -= (v + 0.45 * t).min(0.)
            * forehead
            * 0.3
            * (1. - smooth(1., 1.7, -v / t))
            * (1. - smooth(0.8, 1.7, u.abs()));
        if mu == 0. && mv == 0. {
            return None;
        }
        let (u, v) = (u + mu, v + mv);
        Some((
            self.mid[0] + (u * cs - v * sn) * self.unit,
            self.mid[1] + (u * sn + v * cs) * self.unit,
        ))
    }
}

type Kept = Mutex<Vec<(u64, usize, Arc<Field>)>>;
static KEPT: Kept = Mutex::new(Vec::new());

/// The field of all strokes and faces, continued from the last one that is
/// still right.
fn liquified(v: &Value, w: usize, h: usize) -> Arc<Field> {
    let empty = Field::new(w, h);
    let mut marks = vec![{
        let mut s = std::collections::hash_map::DefaultHasher::new();
        (empty.w, empty.h).hash(&mut s);
        s.finish()
    }];
    let strokes = v["strokes"]
        .as_array()
        .map(|l| &l[..l.len().min(MAX_STROKES)])
        .unwrap_or_default();
    for s in strokes {
        let mut n = std::collections::hash_map::DefaultHasher::new();
        (marks[marks.len() - 1], s.to_string()).hash(&mut n);
        marks.push(n.finish());
    }
    let start = KEPT
        .lock()
        .unwrap()
        .iter()
        .filter(|k| k.1 <= strokes.len() && marks[k.1] == k.0)
        .max_by_key(|k| k.1)
        .map(|k| (k.1, k.2.clone()));
    let (from, field) = start.unwrap_or_else(|| (0, Arc::new(empty)));
    let mut field = field;
    if from < strokes.len() {
        let new = Arc::make_mut(&mut field);
        for s in &strokes[from..] {
            new.stroke(s);
        }
        let mut kept = KEPT.lock().unwrap();
        kept.retain(|k| !(k.1 == from && k.0 == marks[from]));
        kept.push((marks[strokes.len()], strokes.len(), field.clone()));
        if kept.len() > 8 {
            kept.remove(0);
        }
    }
    let faces = v["faces"].as_array().map(Vec::as_slice).unwrap_or_default();
    if !faces.is_empty() {
        let new = Arc::make_mut(&mut field);
        for f in faces.iter().take(20) {
            new.face(f);
        }
    }
    field
}

fn quad(v: &Value) -> Option<[[f32; 2]; 4]> {
    let l = v.as_array().filter(|l| l.len() == 4)?;
    let mut out = [[0.; 2]; 4];
    for (o, p) in out.iter_mut().zip(l) {
        *o = [p[0].as_f64()? as f32, p[1].as_f64()? as f32];
    }
    Some(out)
}

/// Reshape a picture. Returns it with how much of each pixel it still
/// covers, or None when nothing moves.
/// Fill what a bend has left without a picture, as `edge` says, or say how
/// much of each pixel is covered.
fn closed(v: &Value, out: Pic, cover: Vec<f32>) -> (Pic, Option<Vec<f32>>) {
    let hole: Vec<bool> = cover.iter().map(|c| *c < 0.999).collect();
    if hole.iter().all(|h| !*h) {
        return (out, None);
    }
    if v["edge"] == "clear" || hole.iter().all(|h| *h) {
        return (out, Some(cover));
    }
    let whole = if v["edge"] == "smooth" {
        repair::even(&out, &hole)
    } else {
        repair::content(&out, &hole, 1)
    };
    (whole, None)
}
/// Take every pixel from the place `from` names. What would come from beyond
/// the picture is a hole.
fn bent(
    v: &Value,
    pic: &Pic,
    from: impl Fn(f32, f32) -> (f32, f32) + Sync,
) -> (Pic, Option<Vec<f32>>) {
    let (w, h) = (pic.w, pic.h);
    let (wf, hf) = (w as f32, h as f32);
    let cover: Vec<f32> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = from((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
            // A pixel of slack: a bend that only just moves the edge has none.
            (x.min(wf - x).min(y.min(hf - y)) + 2.5).clamp(0., 1.)
        })
        .collect();
    closed(v, pic.warp(from), cover)
}

pub(crate) fn draw(v: &Value, pic: &Pic) -> Option<(Pic, Option<Vec<f32>>)> {
    let (w, h) = (pic.w, pic.h);
    let (wf, hf) = (w as f32, h as f32);
    match v["type"].as_str()? {
        "liquify" => {
            let field = liquified(v, w, h);
            let (kx, ky) = (field.w as f32 / wf, field.h as f32 / hf);
            let out = pic.warp(|x, y| {
                let d = field.at(x * kx, y * ky);
                if d[0].abs() + d[1].abs() < 1e-4 {
                    (x, y)
                } else {
                    (x + d[0] / kx, y + d[1] / ky)
                }
            });
            Some((out, None))
        }
        "puppet" => {
            let list = pins(&v["pins"], (wf, hf));
            if list.iter().all(|(p, q)| p == q) {
                return None;
            }
            let back: Vec<_> = list.into_iter().map(|(p, q)| (q, p)).collect();
            let soft = v["mode"] == "similar";
            // On the grid first: the pins are many, the pixels more.
            let mut field = Field::new(w, h);
            let (kx, ky) = (field.w as f32 / wf, field.h as f32 / hf);
            let gw = field.w;
            field.d.par_iter_mut().enumerate().for_each(|(i, d)| {
                let x = ((i % gw) as f32 + 0.5) / kx;
                let y = ((i / gw) as f32 + 0.5) / ky;
                let (u, v) = super::warp::pinned(&back, soft, x, y);
                *d = [(u - x) * kx, (v - y) * ky];
            });
            Some(bent(v, pic, |x, y| {
                let d = field.at(x * kx, y * ky);
                (x + d[0] / kx, y + d[1] / ky)
            }))
        }
        "perspective" => {
            let maps: Vec<([f32; 8], [f32; 8])> = v["quads"]
                .as_array()?
                .iter()
                .take(6)
                .filter_map(|q| {
                    let size = |q: [[f32; 2]; 4]| q.map(|p| [p[0] * wf, p[1] * hf]);
                    let to = square_to(size(quad(&q["to"])?))?;
                    Some((invert(&to)?, square_to(size(quad(&q["from"])?))?))
                })
                .collect();
            if maps.is_empty() {
                return None;
            }
            Some(bent(v, pic, |x, y| {
                let (mut sum, mut sx, mut sy) = (0., 0., 0.);
                for (back, from) in &maps {
                    let (a, b) = project(back, x, y);
                    let out = (-a).max(a - 1.).max(-b).max(b - 1.).max(0.);
                    let k = (0.002 / (0.002 + out)).powi(4).max(1e-12);
                    let (px, py) = project(from, a.clamp(-3., 4.), b.clamp(-3., 4.));
                    sum += k;
                    sx += px * k;
                    sy += py * k;
                }
                (
                    (sx / sum).clamp(-wf, 2. * wf),
                    (sy / sum).clamp(-hf, 2. * hf),
                )
            }))
        }
        "free" => {
            let mut place = Place::new(v, w, h);
            // Left out, the box is the whole picture.
            place.w = (number(v, "w", 0., 8., 1.) as f32 * wf).max(1.);
            place.h = (number(v, "h", 0., 8., 1.) as f32 * hf).max(1.);
            place.warp = Warp::new(&v["warp"]);
            let still = place.warp.is_none()
                && place.turn == (0., 1.)
                && place.flip == (false, false)
                && (place.w, place.h) == (wf, hf)
                && (place.cx, place.cy) == (wf / 2., hf / 2.);
            if still {
                return None;
            }
            let (px, cover) = drape(
                w,
                h,
                (place.w, place.h),
                |u, v| place.point((u - 0.5) * place.w, (v - 0.5) * place.h),
                |u, v| pic.fine(u * wf, v * hf),
            );
            let out = Pic { w, h, px };
            Some(closed(v, out, cover))
        }
        _ => None,
    }
}

pub(crate) fn valid(v: &Value) -> bool {
    let num = |x: &Value, lo: f64, hi: f64| x.as_f64().is_some_and(|n| (lo..=hi).contains(&n));
    let point = |p: &Value, n: usize| {
        p.as_array()
            .is_some_and(|p| p.len() == n && p.iter().all(|x| num(x, -5., 6.)))
    };
    let points = |x: &Value, n: usize| {
        x.as_array()
            .is_some_and(|l| l.len() == n && l.iter().all(|p| point(p, 2)))
    };
    let list = |x: &Value, max: usize, ok: &dyn Fn(&serde_json::Map<String, Value>) -> bool| {
        x.as_array()
            .is_some_and(|l| l.len() <= max && l.iter().all(|o| o.as_object().is_some_and(ok)))
    };
    v.as_object().is_some_and(|o| {
        o.iter().all(|(k, x)| match k.as_str() {
            "type" => x.as_str().is_some_and(|t| TYPES.contains(&t)),
            "strokes" => list(x, MAX_STROKES, &|s| {
                s.iter().all(|(k, x)| match k.as_str() {
                    "tool" => x.as_str().is_some_and(|t| BRUSHES.contains(&t)),
                    "size" => num(x, 0.005, 2.),
                    "strength" => num(x, 0., 100.),
                    "p" => x
                        .as_array()
                        .is_some_and(|l| l.len() <= 4000 && l.iter().all(|p| point(p, 2))),
                    _ => false,
                })
            }),
            "faces" => list(x, 20, &|f| {
                f.iter().all(|(k, x)| match k.as_str() {
                    "x" | "y" | "w" | "h" => num(x, -1., 3.),
                    "angle" => num(x, -180., 180.),
                    "points" => x
                        .as_object()
                        .is_some_and(|o| o.len() <= 5 && o.values().all(|p| point(p, 2))),
                    k => FACE.contains(&k) && num(x, -100., 100.),
                })
            }),
            "pins" => super::warp::valid_pins(x),
            "mode" => matches!(x.as_str(), Some("rigid" | "similar")),
            "quads" => list(x, 6, &|q| {
                q.iter()
                    .all(|(k, x)| matches!(k.as_str(), "from" | "to") && points(x, 4))
            }),
            "x" | "y" => num(x, -3., 4.),
            "w" | "h" => num(x, 0., 8.),
            "angle" => num(x, -180., 180.),
            "flip" | "flipY" => x.is_boolean(),
            "warp" => super::warp::valid(x),
            "edge" => matches!(x.as_str(), Some("fill" | "smooth" | "clear")),
            _ => false,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ramp(w: usize, h: usize) -> Pic {
        Pic {
            w,
            h,
            px: (0..w * h)
                .map(|i| [(i % w) as f32 / w as f32, (i / w) as f32 / h as f32, 0.2])
                .collect(),
        }
    }
    fn go(v: Value, w: usize, h: usize) -> Pic {
        assert!(valid(&v), "{v}");
        draw(&v, &ramp(w, h)).unwrap().0
    }
    fn at(p: &Pic, x: f32, y: f32) -> [f32; 2] {
        let c = p.at(x * p.w as f32, y * p.h as f32);
        [c[0], c[1]]
    }

    #[test]
    fn pushing_carries_the_picture_along() {
        let v = json!({"type": "liquify", "strokes": [
            {"tool": "push", "p": [[0.4, 0.5], [0.5, 0.5]], "size": 0.5, "strength": 100}]});
        let small = go(v.clone(), 300, 200);
        // What was near 0.41 is now at 0.5.
        let c = at(&small, 0.5, 0.5);
        assert!((0.38..0.44).contains(&c[0]), "{c:?}");
        assert!((at(&small, 0.9, 0.5)[0] - 0.9).abs() < 0.01);
        // The same at another size.
        let large = go(v, 900, 600);
        assert!((at(&large, 0.5, 0.5)[0] - c[0]).abs() < 0.012);
    }

    #[test]
    fn frozen_places_stay() {
        let v = json!({"type": "liquify", "strokes": [
            {"tool": "freeze", "p": [[0.5, 0.5]], "size": 0.6},
            {"tool": "push", "p": [[0.4, 0.5], [0.6, 0.5]], "size": 0.4, "strength": 100}]});
        let c = at(&go(v, 240, 200), 0.5, 0.5);
        assert!((c[0] - 0.5).abs() < 0.012, "{c:?}");
    }

    #[test]
    fn pins_hold_and_pull() {
        let v = json!({"type": "puppet", "pins": [[0.1, 0.1, 0.0, 0.0], [0.9, 0.1, 0.0, 0.0],
            [0.1, 0.9, 0.0, 0.0], [0.9, 0.9, 0.0, 0.0], [0.5, 0.5, 0.1, 0.05]]});
        let p = go(v, 300, 240);
        let c = at(&p, 0.6, 0.55);
        assert!(
            (c[0] - 0.5).abs() < 0.02 && (c[1] - 0.5).abs() < 0.02,
            "{c:?}"
        );
        let c = at(&p, 0.1, 0.1);
        assert!((c[0] - 0.1).abs() < 0.02, "{c:?}");
    }

    #[test]
    fn a_plane_goes_from_quad_to_quad() {
        let v = json!({"type": "perspective", "quads": [{
            "from": [[0.3, 0.2], [0.7, 0.2], [0.8, 0.8], [0.2, 0.8]],
            "to": [[0.2, 0.2], [0.8, 0.2], [0.8, 0.8], [0.2, 0.8]]}]});
        let p = go(v, 300, 300);
        let c = at(&p, 0.21, 0.21);
        assert!(
            (c[0] - 0.305).abs() < 0.02 && (c[1] - 0.21).abs() < 0.02,
            "{c:?}"
        );
    }

    #[test]
    fn sliders_move_a_face_and_nothing_else() {
        let v = json!({"type": "liquify", "faces": [{"x": 0.5, "y": 0.5, "w": 0.3, "h": 0.5,
            "eyeSize": 100, "smile": 60, "jaw": -80, "chin": 50, "noseWidth": -50}]});
        let p = go(v, 400, 300);
        let still = ramp(400, 300);
        let moved =
            p.px.iter()
                .zip(&still.px)
                .filter(|(a, b)| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() > 0.003)
                .count();
        assert!(moved > 2000, "{moved}");
        assert!((at(&p, 0.05, 0.1)[0] - 0.05).abs() < 0.004);
        // Larger eyes: near the eye the source is closer to its middle.
        let e = 0.5 - 0.42 * 0.15;
        let c = at(&p, e - 0.02, 0.5 - 0.13 * 0.25);
        assert!(c[0] > e - 0.0185, "{c:?}");
    }

    #[test]
    fn a_turned_picture_gets_its_corners_filled() {
        let v = json!({"type": "free", "angle": 10, "edge": "smooth"});
        let p = go(v, 200, 160);
        assert!(p.px.iter().all(|c| c[2] > 0.1));
        let (_, cover) = draw(
            &json!({"type": "free", "angle": 10, "edge": "clear"}),
            &ramp(200, 160),
        )
        .unwrap();
        assert_eq!(cover.unwrap()[0], 0.);
        assert!(draw(&json!({"type": "free"}), &ramp(20, 20)).is_none());
    }
}
