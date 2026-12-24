//! Working on the photo itself: the box around text, shapes and placed photos,
//! the pen, brushes, clone sources, pins, nets, faces, planes and notes, as in
//! the browser's handles.js. Places are kept in parts of the canvas; here they
//! are points of the screen, counted from the photo's corner.
use super::catalog::{Brush, DRAW, Param};
use super::draw::{list_of, mask_of, walk};
use super::tools::{Naming, Tool};
use super::{DIM, LINE, Lumen, Msg, PANEL, TEXT, Want, theme};
use gpui::{
    AnyElement, Bounds, Context, Hsla, Modifiers, MouseDownEvent, PathBuilder, Pixels, Point,
    RenderImage, Window, canvas, div, img, point, prelude::*, px, quad, rgb, rgba, size,
};
use serde_json::{Value as V, json};
use std::sync::Arc;
use std::time::Duration;

type P = [f64; 2];
/// A point of the pen: its place, the handle before it and the one after it,
/// both counted from the place.
type Knot = [f64; 6];

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Work {
    Text,
    Shape,
    Pen,
    Image,
    Paint,
    Liquify,
    Puppet,
    Perspective,
    Free,
}

/// What the pointer works on, and the section its values stand in.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Subject {
    work: Work,
    at: &'static str,
}

/// A box on the photo: middle and size in parts of the canvas, turn in degrees.
#[derive(Clone, Debug)]
pub(super) struct Frame {
    mid: P,
    size: P,
    angle: f64,
    flip: [bool; 2],
    warp: V,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Grip {
    CropQuad(usize),
    Corner(usize),
    Net(usize),
    Pin(usize),
    /// One of the eight points of a box: -1, 0 or 1 across and down.
    Size(i8, i8),
    Turn,
    /// A point of the pen: its line and its place on it.
    Knot(usize, usize),
    /// Its handle before (1) or after (2) it.
    Ear(usize, usize, usize),
    Quad(usize, usize),
    FaceWide,
    FaceTall,
    FaceTurn,
    FacePoint(usize),
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Square,
    Round,
    Turn,
    Pin,
    Eye,
    Knot,
}

struct Handle {
    at: P,
    look: Look,
    grip: Grip,
    on: bool,
}

#[derive(Default)]
struct Outline {
    p: Vec<P>,
    closed: bool,
    thin: bool,
    shade: bool,
}

/// What a press on the photo has started.
pub(super) enum Drag {
    Grip {
        grip: Grip,
        sub: Option<Subject>,
        press: P,
        from: P,
        old: V,
        frame: Option<Frame>,
        moved: bool,
        alt: bool,
        double: bool,
    },
    Move {
        sub: Subject,
        press: P,
        old: V,
        frame: Frame,
    },
    /// A pin just set, in the object `home` of the layer.
    Pin {
        home: String,
        frame: Option<Frame>,
    },
    /// A point just set: dragging pulls its handles, or moves it on a line.
    Knot {
        sub: Subject,
        frame: Frame,
        at: (usize, usize),
        press: P,
        moves: bool,
    },
    Shape {
        sub: Subject,
        press: P,
    },
    Face {
        press: P,
        old: V,
    },
    Quad {
        press: P,
    },
    /// The straight line of a tool, or of the crop tool's ruler.
    Line {
        press: P,
        ruler: bool,
    },
    Patch {
        press: P,
    },
    Outline,
    /// Along the pointer; `live` when it is developed while drawing.
    Stroke {
        live: bool,
        from: usize,
    },
    Push,
    Keep,
    Measure,
}

const FACE: [(&str, P); 5] = [
    ("eyeL", [-0.42, -0.13]),
    ("eyeR", [0.42, -0.13]),
    ("nose", [0., 0.18]),
    ("mouthL", [-0.33, 0.48]),
    ("mouthR", [0.33, 0.48]),
];
const UNIT: [P; 4] = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];

fn r4(v: f64) -> f64 {
    (v * 1e4).round() / 1e4
}
fn r1(v: f64) -> f64 {
    (v * 10.).round() / 10.
}
fn num(v: &V, key: &str, def: f64) -> f64 {
    v[key].as_f64().unwrap_or(def)
}
fn at(v: &V, i: usize) -> f64 {
    v[i].as_f64().unwrap_or(0.)
}
fn pair(v: &V) -> P {
    [at(v, 0), at(v, 1)]
}
fn array(v: &V) -> &[V] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn turn(p: P, degrees: f64) -> P {
    let (s, c) = degrees.to_radians().sin_cos();
    [p[0] * c - p[1] * s, p[0] * s + p[1] * c]
}
fn apart(a: P, b: P) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
/// Within half a turn of upright.
fn upright(angle: f64) -> f64 {
    (angle + 180.).rem_euclid(360.) - 180.
}

impl Frame {
    /// From the unit square of the box to the photo of the size `s`.
    fn out(&self, s: P, u: f64, v: f64) -> P {
        let q = [
            (u - 0.5) * self.size[0] * s[0],
            (v - 0.5) * self.size[1] * s[1],
        ];
        let q = turn(q, self.angle);
        [self.mid[0] * s[0] + q[0], self.mid[1] * s[1] + q[1]]
    }
    /// And back.
    fn unit(&self, s: P, p: P) -> P {
        let q = [p[0] - self.mid[0] * s[0], p[1] - self.mid[1] * s[1]];
        let q = turn(q, -self.angle);
        [
            q[0] / (self.size[0] * s[0]).max(1e-6) + 0.5,
            q[1] / (self.size[1] * s[1]).max(1e-6) + 0.5,
        ]
    }
    fn mirrored(&self, p: P) -> P {
        std::array::from_fn(|k| if self.flip[k] { 1. - p[k] } else { p[k] })
    }
    /// A point of the pen, or the end of one of its handles.
    fn knot(&self, s: P, k: &Knot, ear: usize) -> P {
        let (x, y) = if ear > 0 {
            (k[2 * ear], k[2 * ear + 1])
        } else {
            (0., 0.)
        };
        let [u, v] = self.mirrored([k[0] + x, k[1] + y]);
        self.out(s, u, v)
    }
    fn pen(&self, s: P, p: P) -> P {
        self.mirrored(self.unit(s, p))
    }
}

/// The view of the unit square through the corners `q`.
fn square_to(q: [P; 4]) -> Option<impl Fn(f64, f64) -> P> {
    let [a, b, c, d] = q;
    let (dx1, dy1) = (b[0] - c[0], b[1] - c[1]);
    let (dx2, dy2) = (d[0] - c[0], d[1] - c[1]);
    let sx = a[0] - b[0] + c[0] - d[0];
    let sy = a[1] - b[1] + c[1] - d[1];
    let det = dx1 * dy2 - dx2 * dy1;
    if det.abs() < 1e-9 {
        return None;
    }
    let g = (sx * dy2 - dx2 * sy) / det;
    let h = (dx1 * sy - sx * dy1) / det;
    Some(move |u: f64, v: f64| {
        let w = g * u + h * v + 1.;
        let w = if w == 0. { 1e-4 } else { w };
        std::array::from_fn(|k| {
            ((b[k] - a[k] + g * b[k]) * u + (d[k] - a[k] + h * d[k]) * v + a[k]) / w
        })
    })
}

/// Where a bend with a net or free corners takes a point of the square. The
/// named bends are left to the engine: the box shows the plain outline then.
fn bent(warp: &V, u: f64, v: f64) -> P {
    let (mut u, mut v) = (u, v);
    if let Some(net) = warp["net"].as_array().filter(|n| n.len() == 16) {
        let bern = |t: f64| {
            let r = 1. - t;
            [r * r * r, 3. * t * r * r, 3. * t * t * r, t * t * t]
        };
        let (a, b) = (bern(u), bern(v));
        for (i, by) in net.iter().enumerate() {
            let k = a[i % 4] * b[i / 4];
            u += at(by, 0) * k;
            v += at(by, 1) * k;
        }
    }
    let c = &warp["corners"];
    if c.is_array() {
        let to = std::array::from_fn(|i| [UNIT[i][0] + at(&c[i], 0), UNIT[i][1] + at(&c[i], 1)]);
        if let Some(f) = square_to(to) {
            return f(u, v);
        }
    }
    [u, v]
}

/// Pins as the engine moves them: what lies between turns rather than
/// stretches. Each pair is where a pin was and where it is now.
fn pinned(pins: &[(P, P)], loose: bool, p: P) -> P {
    let w: Vec<f64> = pins
        .iter()
        .map(|(a, _)| 1. / ((a[0] - p[0]).powi(2) + (a[1] - p[1]).powi(2) + 1e-3))
        .collect();
    let sum: f64 = w.iter().sum();
    if sum <= 0. {
        return p;
    }
    let mean = |to: usize, k: usize| -> f64 {
        let one = |(i, (a, b)): (usize, &(P, P))| w[i] * if to == 0 { a[k] } else { b[k] };
        pins.iter().enumerate().map(one).sum::<f64>() / sum
    };
    let (a, b) = ([mean(0, 0), mean(0, 1)], [mean(1, 0), mean(1, 1)]);
    let (mut dot, mut cross, mut size) = (0., 0., 0.);
    for (i, (from, to)) in pins.iter().enumerate() {
        let u = [from[0] - a[0], from[1] - a[1]];
        let v = [to[0] - b[0], to[1] - b[1]];
        let k = w[i] / sum;
        dot += k * (u[0] * v[0] + u[1] * v[1]);
        cross += k * (u[0] * v[1] - u[1] * v[0]);
        size += k * (u[0] * u[0] + u[1] * u[1]);
    }
    let len = f64::hypot(dot, cross);
    let (mut c, mut s) = if len > 1e-9 {
        (dot / len, cross / len)
    } else {
        (1., 0.)
    };
    if loose && size > 1e-9 {
        let k = (len / size).clamp(0.05, 20.);
        c *= k;
        s *= k;
    }
    let q = [p[0] - a[0], p[1] - a[1]];
    [b[0] + q[0] * c - q[1] * s, b[1] + q[0] * s + q[1] * c]
}

// ---- The pen

fn knot(v: &V) -> Knot {
    std::array::from_fn(|i| at(v, i))
}
fn curved(k: &Knot) -> bool {
    k[2..].iter().any(|v| *v != 0.)
}
fn knot_json(k: &Knot) -> V {
    if curved(k) {
        json!(k.map(r4))
    } else {
        json!([r4(k[0]), r4(k[1])])
    }
}
fn on_curve(a: &Knot, b: &Knot, t: f64) -> P {
    let r = 1. - t;
    std::array::from_fn(|i| {
        let (p, q) = (a[i], a[i] + a[4 + i]);
        let (s, e) = (b[i] + b[2 + i], b[i]);
        r * r * r * p + 3. * r * r * t * q + 3. * r * t * t * s + t * t * t * e
    })
}
/// The pieces of a line: both ends, and the place of the first one.
fn pieces(part: &V) -> Vec<(Knot, Knot, usize)> {
    let p: Vec<Knot> = array(&part["points"]).iter().map(knot).collect();
    let n = p.len();
    let last = if part["closed"] == true {
        n
    } else {
        n.saturating_sub(1)
    };
    (0..last).map(|i| (p[i], p[(i + 1) % n], i)).collect()
}
/// Splits the piece between `a` and `b` at `t`: changes the handles of both
/// and gives the point between them.
fn split(a: &mut Knot, b: &mut Knot, t: f64) -> Knot {
    let m = on_curve(a, b, t);
    if !curved(a) && !curved(b) {
        return [m[0], m[1], 0., 0., 0., 0.];
    }
    let mix = |p: P, q: P| -> P { std::array::from_fn(|j| p[j] + (q[j] - p[j]) * t) };
    let (p, q) = ([a[0], a[1]], [b[0], b[1]]);
    let out = [a[0] + a[4], a[1] + a[5]];
    let back = [b[0] + b[2], b[1] + b[3]];
    let (pa, ab, bq) = (mix(p, out), mix(out, back), mix(back, q));
    let (l, r) = (mix(pa, ab), mix(ab, bq));
    a[4] = pa[0] - p[0];
    a[5] = pa[1] - p[1];
    b[2] = bq[0] - q[0];
    b[3] = bq[1] - q[1];
    [
        m[0],
        m[1],
        l[0] - m[0],
        l[1] - m[1],
        r[0] - m[0],
        r[1] - m[1],
    ]
}

/// Draws the box of a pen shape close around its lines, so that it can be
/// moved as a whole. False when it already is, or there is nothing.
fn fit_path(shape: &mut V, b: &Frame, s: P) -> bool {
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for part in array(&shape["paths"]) {
        let mut all = pieces(part);
        if all.is_empty() {
            all = array(&part["points"])
                .iter()
                .map(|p| (knot(p), knot(p), 0))
                .collect();
        }
        for (p, q, _) in all {
            for i in 0..=16 {
                let c = on_curve(&p, &q, f64::from(i) / 16.);
                for k in 0..2 {
                    lo[k] = lo[k].min(c[k]);
                    hi[k] = hi[k].max(c[k]);
                }
            }
        }
    }
    let size = [hi[0] - lo[0], hi[1] - lo[1]];
    if !(size[0] > 0.0005 || size[1] > 0.0005)
        || lo[0].abs() + lo[1].abs() + (hi[0] - 1.).abs() + (hi[1] - 1.).abs() < 0.001
    {
        return false;
    }
    let k = size.map(|v| v.max(0.001));
    let mid = [lo[0] + size[0] / 2., lo[1] + size[1] / 2.];
    let [u, v] = b.mirrored(mid);
    let to = b.out(s, u, v);
    let r5 = |v: f64| (v * 1e5).round() / 1e5;
    for part in list_of(shape, "paths") {
        for p in list_of(part, "points") {
            let mut c = knot(p);
            for i in 0..6 {
                c[i] = r5(if i < 2 {
                    (c[i] - mid[i]) / k[i] + 0.5
                } else {
                    c[i] / k[i % 2]
                });
            }
            *p = if curved(&c) {
                json!(c)
            } else {
                json!([c[0], c[1]])
            };
        }
    }
    shape["x"] = json!(r4(to[0] / s[0]));
    shape["y"] = json!(r4(to[1] / s[1]));
    shape["w"] = json!(r5(b.size[0] * k[0]));
    shape["h"] = json!(r5(b.size[1] * k[1]));
    true
}

/// The same plane seen straight from the front.
pub(super) fn straight_quad(q: &V) -> V {
    let p: [P; 4] = std::array::from_fn(|i| pair(&q[i]));
    let mid: P = std::array::from_fn(|k| p.iter().map(|c| c[k]).sum::<f64>() / 4.);
    let len = |a: usize, b: usize, k: usize| (p[a][k] - p[b][k]).abs();
    let w = (len(0, 1, 0) + len(3, 2, 0)) / 4.;
    let h = (len(0, 3, 1) + len(1, 2, 1)) / 4.;
    let to = [[-w, -h], [w, -h], [w, h], [-w, h]];
    json!(to.map(|c| [r4(mid[0] + c[0]), r4(mid[1] + c[1])]))
}

fn inside(area: &[P], p: P) -> bool {
    let mut hit = false;
    let mut j = area.len().wrapping_sub(1);
    for i in 0..area.len() {
        let (a, b) = (area[i], area[j]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            hit = !hit;
        }
        j = i;
    }
    hit
}

/// Writes a changed box back into the values it came from. `b` is the box
/// at the start with the values `old`, `n` the one wanted now.
fn put_frame(work: Work, v: &mut V, old: &V, b: &Frame, n: &Frame, s: P) {
    let angle = upright(n.angle);
    match work {
        Work::Image => {
            v["x"] = json!(r4((n.mid[0] - 0.5).clamp(-2., 2.)));
            v["y"] = json!(r4((n.mid[1] - 0.5).clamp(-2., 2.)));
            let k = n.size[0] / b.size[0].max(1e-9);
            v["scale"] = json!(r4((num(old, "scale", 1.) * k).clamp(0.05, 10.)));
        }
        Work::Text => {
            // The text hangs on the edge it is set from; carry that along.
            let hang = [
                (num(old, "x", 0.5) - b.mid[0]) * s[0],
                (num(old, "y", 0.5) - b.mid[1]) * s[1],
            ];
            let l = turn(hang, -b.angle);
            let k: P = std::array::from_fn(|i| n.size[i] / b.size[i].max(1e-9));
            let by = turn([l[0] * k[0], l[1] * k[1]], angle);
            v["x"] = json!(r4((n.mid[0] + by[0] / s[0]).clamp(-3., 4.)));
            v["y"] = json!(r4((n.mid[1] + by[1] / s[1]).clamp(-3., 4.)));
            let room = num(old, "room", 0.);
            let down = old["vertical"] == true;
            let stretch = |v: &mut V, key: &str, k: f64| {
                if k != 1. {
                    v[key] = json!((num(old, key, 100.) * k).clamp(10., 500.).round());
                }
            };
            if (k[0] - k[1]).abs() < 1e-6 {
                if k[0] != 1. {
                    let size = (num(old, "size", 8.) * k[0]).clamp(0.1, 400.);
                    v["size"] = json!((size * 100.).round() / 100.);
                    if room > 0. {
                        v["room"] = json!(r4((room * k[0]).clamp(0.02, 8.)));
                    }
                }
            } else if room > 0. && !down && k[1] == 1. {
                v["room"] = json!(r4((room * k[0]).clamp(0.02, 8.)));
            } else if room > 0. && down && k[0] == 1. {
                v["room"] = json!(r4((room * k[1]).clamp(0.02, 8.)));
            } else {
                stretch(v, "wide", k[0]);
                stretch(v, "tall", k[1]);
            }
        }
        _ => {
            v["x"] = json!(r4(n.mid[0].clamp(-3., 4.)));
            v["y"] = json!(r4(n.mid[1].clamp(-3., 4.)));
            v["w"] = json!(r4(n.size[0].clamp(0.001, 8.)));
            v["h"] = json!(r4(n.size[1].clamp(0.001, 8.)));
        }
    }
    if angle != b.angle || v["angle"].is_number() {
        v["angle"] = json!(r1(angle));
    }
}

/// The box after dragging the point (`hx`, `hy`) of `b` to `p`.
fn resized(b: &Frame, s: P, (hx, hy): (i8, i8), p: P, middle: bool, keep: bool) -> Frame {
    let q = b.unit(s, p);
    let grow = |h: i8, q: f64| {
        let k = match (h, middle) {
            (0, _) => return 1.,
            (1, true) => 2. * q - 1.,
            (_, true) => 1. - 2. * q,
            (1, _) => q,
            _ => 1. - q,
        };
        k.max(0.01)
    };
    let (mut kx, mut ky) = (grow(hx, q[0]), grow(hy, q[1]));
    if keep {
        let a = (b.size[0] * s[0]).powi(2);
        let c = (b.size[1] * s[1]).powi(2);
        kx = (kx * a + ky * c) / (a + c).max(1e-9);
        ky = kx;
    }
    let mid = |h: i8, k: f64| match h {
        _ if middle => 0.5,
        0 => 0.5,
        1 => k / 2.,
        _ => 1. - k / 2.,
    };
    let c = b.out(s, mid(hx, kx), mid(hy, ky));
    Frame {
        mid: [c[0] / s[0], c[1] / s[1]],
        size: [b.size[0] * kx, b.size[1] * ky],
        ..b.clone()
    }
}

fn frame(v: &V, w: f64, h: f64) -> Frame {
    Frame {
        mid: [num(v, "x", 0.5), num(v, "y", 0.5)],
        size: [num(v, "w", w), num(v, "h", h)],
        angle: num(v, "angle", 0.),
        flip: [v["flip"] == true, v["flipY"] == true],
        warp: v["warp"].clone(),
    }
}

/// Pins of `home` as pairs of places in points of the screen.
fn pin_pairs(home: &V, scale: P) -> Vec<(P, P)> {
    array(&home["pins"])
        .iter()
        .map(|p| {
            (
                [at(p, 0) * scale[0], at(p, 1) * scale[1]],
                [
                    (at(p, 0) + at(p, 2)) * scale[0],
                    (at(p, 1) + at(p, 3)) * scale[1],
                ],
            )
        })
        .collect()
}

/// A new pin that holds the place `q` it is set on, moved or not.
fn new_pin(home: &V, scale: P, q: P) -> V {
    let back: Vec<(P, P)> = pin_pairs(home, scale)
        .into_iter()
        .map(|(a, b)| (b, a))
        .collect();
    let here = [q[0] * scale[0], q[1] * scale[1]];
    let from = if back.is_empty() {
        here
    } else {
        pinned(&back, home["mode"] == "similar", here)
    };
    let p = [r4(from[0] / scale[0]), r4(from[1] / scale[1])];
    json!([p[0], p[1], r4(q[0] - p[0]), r4(q[1] - p[1])])
}

fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn chance() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos() / 997 % 1_000_000)
}

/// Kept or frozen strokes as a red film, with what was rubbed out again.
fn film(strokes: &[(&V, bool)], w: usize, h: usize) -> Option<Arc<RenderImage>> {
    let mut on = vec![false; w * h];
    let short = w.min(h) as f64;
    for (s, erase) in strokes {
        let r = (num(s, "size", 0.04) * short / 2.).max(0.5);
        let p: Vec<P> = array(&s["p"])
            .iter()
            .map(|p| [at(p, 0) * w as f64, at(p, 1) * h as f64])
            .collect();
        for i in 0..p.len() {
            let (a, b) = (p[i.saturating_sub(1)], p[i]);
            let range = |k: usize, max: usize| {
                let lo = (a[k].min(b[k]) - r).max(0.) as usize;
                let hi = (a[k].max(b[k]) + r + 1.).clamp(0., max as f64) as usize;
                lo..hi
            };
            let d = [b[0] - a[0], b[1] - a[1]];
            let len = (d[0] * d[0] + d[1] * d[1]).max(1e-9);
            for y in range(1, h) {
                for x in range(0, w) {
                    let q = [x as f64 + 0.5 - a[0], y as f64 + 0.5 - a[1]];
                    let t = ((q[0] * d[0] + q[1] * d[1]) / len).clamp(0., 1.);
                    if apart(q, [d[0] * t, d[1] * t]) <= r {
                        on[y * w + x] = !erase;
                    }
                }
            }
        }
    }
    let px: Vec<u8> = on
        .iter()
        .flat_map(|on| {
            if *on {
                [0x32, 0x48, 0xfc, 0x60]
            } else {
                [0; 4]
            }
        })
        .collect();
    let image = image::RgbaImage::from_raw(w as u32, h as u32, px)?;
    Some(Arc::new(RenderImage::new([image::Frame::new(image)])))
}

/// Something drawn over the photo.
enum Ink {
    Path {
        p: Vec<Point<Pixels>>,
        closed: bool,
        width: f32,
        color: Hsla,
        dash: Option<[f32; 2]>,
    },
    /// Everything of `outer` except what `p` surrounds.
    Around(Bounds<Pixels>, Vec<Point<Pixels>>, Hsla),
    Dot {
        at: Point<Pixels>,
        r: f32,
        round: bool,
        fill: Hsla,
        edge: Hsla,
        width: f32,
    },
}

impl Ink {
    fn paint(self, window: &mut Window) {
        match self {
            Ink::Path {
                p,
                closed,
                width,
                color,
                dash,
            } => {
                let Some(first) = p.first() else { return };
                let mut path = PathBuilder::stroke(px(width));
                if let Some(d) = dash {
                    path = path.dash_array(&d.map(px));
                }
                path.move_to(*first);
                for q in &p[1..] {
                    path.line_to(*q);
                }
                if closed {
                    path.line_to(*first);
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
            Ink::Around(b, p, color) => {
                let mut path = PathBuilder::fill();
                let end = b.bottom_right();
                path.move_to(b.origin);
                for q in [point(end.x, b.origin.y), end, point(b.origin.x, end.y)] {
                    path.line_to(q);
                }
                path.line_to(b.origin);
                path.close();
                if let Some(first) = p.first() {
                    path.move_to(*first);
                    for q in &p[1..] {
                        path.line_to(*q);
                    }
                    path.line_to(*first);
                    path.close();
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
            Ink::Dot {
                at,
                r,
                round,
                fill,
                edge,
                width,
            } => {
                let r = px(r);
                window.paint_quad(quad(
                    Bounds::new(point(at.x - r, at.y - r), size(r * 2., r * 2.)),
                    if round { r } else { px(1.) },
                    fill,
                    px(width),
                    edge,
                    gpui::BorderStyle::default(),
                ));
            }
        }
    }
}

impl Lumen {
    /// The shown photo's size on the screen.
    fn stage_size(&self) -> P {
        let r = self.picture_rect().size;
        [
            f64::from(f32::from(r.width)).max(1.),
            f64::from(f32::from(r.height)).max(1.),
        ]
    }
    fn on_stage(&self, p: Point<Pixels>) -> P {
        let o = self.picture_rect().origin;
        [
            f64::from(f32::from(p.x - o.x)),
            f64::from(f32::from(p.y - o.y)),
        ]
    }
    /// A place in parts of the canvas, as strokes keep it.
    fn parts(&self, p: P) -> P {
        let s = self.stage_size();
        std::array::from_fn(|k| r4((p[k] / s[k]).clamp(-1., 2.)))
    }

    // ----- what the pointer works on -----------------------------------------

    pub(super) fn subject(&self) -> Option<Subject> {
        if self.tool != Tool::Mask || self.photo.is_none() {
            return None;
        }
        let l = self.current_layer();
        if self.on_content() {
            if l["locked"] == true || l["hidden"] == true {
                return None;
            }
            let whole = self.draw.pen_whole || !self.draw.grip.is_empty();
            let (work, at) = match l["kind"].as_str()? {
                "text" => (Work::Text, "text"),
                "shape" if l["shape"]["type"] == "path" && !whole => (Work::Pen, "shape"),
                "shape" => (Work::Shape, "shape"),
                "image" if l["image"]["asset"].is_string() => (Work::Image, "image"),
                "paint" => (Work::Paint, "paint"),
                "reshape" => (
                    match l["reshape"]["type"].as_str().unwrap_or("liquify") {
                        "puppet" => Work::Puppet,
                        "perspective" => Work::Perspective,
                        "free" => Work::Free,
                        _ => Work::Liquify,
                    },
                    "reshape",
                ),
                _ => return None,
            };
            return Some(Subject { work, at });
        }
        if self.layer_new || self.mask_new || self.layer_pick || self.fx.choose.is_some() {
            return None;
        }
        let m = &mask_of(l)["parts"][self.mask_sel];
        match m["kind"].as_str()? {
            "text" if m["text"].is_object() => Some(Subject {
                work: Work::Text,
                at: "part.text",
            }),
            "path" if m["shape"].is_object() => Some(Subject {
                work: if self.draw.pen_whole {
                    Work::Shape
                } else {
                    Work::Pen
                },
                at: "part.shape",
            }),
            _ => None,
        }
    }

    /// Where the pen shape of the layer or the mask stands.
    fn pen_section(&self) -> Option<&'static str> {
        let l = self.current_layer();
        if self.on_content() {
            (l["shape"]["type"] == "path").then_some("shape")
        } else {
            (mask_of(l)["parts"][self.mask_sel]["kind"] == "path").then_some("part.shape")
        }
    }

    /// Only the engine knows how large set text is and how a placed photo is
    /// cut. None while that is being found out.
    fn ask_box(&self, layer: &V) -> Option<[f64; 5]> {
        let s = self.stage_size();
        let h = (1600. * s[1] / s[0]).round().max(1.) as usize;
        let key = format!("{h}{layer}");
        if let Some(b) = self.draw.boxes.borrow().get(&key) {
            return b.flatten();
        }
        let mut boxes = self.draw.boxes.borrow_mut();
        if boxes.len() > 300 {
            boxes.clear();
        }
        if layer["kind"] != "image" {
            let b = lumen_engine::layer_box(layer, 1600, h);
            boxes.insert(key, Some(b));
            return b;
        }
        boxes.insert(key.clone(), None);
        let (s, layer) = (self.s.clone(), layer.clone());
        self.job(move || Msg::Boxed {
            value: s.layer_box(&layer, 1600, h),
            key,
        });
        None
    }

    fn frame_of(&self, sub: Subject) -> Option<Frame> {
        let v = self.spot(sub.at);
        Some(match sub.work {
            Work::Shape | Work::Pen => frame(v, 0.4, 0.3),
            Work::Free => frame(v, 1., 1.),
            Work::Image => {
                let one = if v["asset"] == lumen_engine::OWN_PHOTO {
                    [0., 0., 1., 1., 0.]
                } else {
                    self.ask_box(&json!({"kind": "image", "image": {"asset": v["asset"]}}))?
                };
                let k = num(v, "scale", 1.);
                Frame {
                    mid: [0.5 + num(v, "x", 0.), 0.5 + num(v, "y", 0.)],
                    size: [one[2] * k, one[3] * k],
                    flip: [v["flip"] == true, false],
                    ..frame(v, 1., 1.)
                }
            }
            Work::Text => {
                let mut plain = v.clone();
                if let Some(o) = plain.as_object_mut() {
                    for k in ["fill", "line", "warp"] {
                        o.remove(k);
                    }
                }
                let b = self.ask_box(&json!({"kind": "text", "text": plain}))?;
                Frame {
                    mid: [b[0], b[1]],
                    size: [b[2], b[3]],
                    ..frame(v, 1., 1.)
                }
            }
            _ => return None,
        })
    }

    // ----- the points that can be dragged now, and the lines to show ----------

    fn grips(&self) -> (Vec<Handle>, Vec<Outline>) {
        let (mut out, mut lines) = (Vec::new(), Vec::new());
        let s = self.stage_size();
        let mut add = |at: P, look, grip, on| out.push(Handle { at, look, grip, on });
        if self.tool == Tool::Crop {
            let Some(p) = &self.photo else {
                return (out, lines);
            };
            let q = &p.edits["cropQuad"];
            if self.draw.crop_view.is_empty() && q.is_array() {
                let [l, t, r, b] = self.crop_now().map(f64::from);
                let p: Vec<P> = (0..4)
                    .map(|i| {
                        [
                            (l + at(&q[i], 0) * (r - l)) * s[0],
                            (t + at(&q[i], 1) * (b - t)) * s[1],
                        ]
                    })
                    .collect();
                for (i, p) in p.iter().enumerate() {
                    add(*p, Look::Square, Grip::CropQuad(i), false);
                }
                lines.push(Outline {
                    p,
                    closed: true,
                    shade: true,
                    ..Outline::default()
                });
            }
            return (out, lines);
        }
        let Some(sub) = self.subject() else {
            return (out, lines);
        };
        let v = self.spot(sub.at);
        match sub.work {
            Work::Text | Work::Shape | Work::Image | Work::Free => {
                let Some(b) = self.frame_of(sub) else {
                    return (out, lines);
                };
                let mut edge = Vec::with_capacity(48);
                for side in 0..4 {
                    for i in 0..12 {
                        let k = f64::from(i) / 12.;
                        let [u, w] = [[k, 0.], [1., k], [1. - k, 1.], [0., 1. - k]][side];
                        let [u, w] = bent(&b.warp, u, w);
                        edge.push(b.out(s, u, w));
                    }
                }
                lines.push(Outline {
                    p: edge,
                    closed: true,
                    ..Outline::default()
                });
                match self.draw.grip {
                    "corners" => {
                        for (i, u) in UNIT.iter().enumerate() {
                            let c = pair(&b.warp["corners"][i]);
                            let p = b.out(s, u[0] + c[0], u[1] + c[1]);
                            add(p, Look::Square, Grip::Corner(i), false);
                        }
                    }
                    "net" => {
                        let p: Vec<P> = (0..16)
                            .map(|i| {
                                let by = pair(&b.warp["net"][i]);
                                let u = (i % 4) as f64 / 3. + by[0];
                                b.out(s, u, (i / 4) as f64 / 3. + by[1])
                            })
                            .collect();
                        for j in 0..4 {
                            for p in [
                                (0..4).map(|i| p[4 * j + i]).collect(),
                                (0..4).map(|i| p[4 * i + j]).collect(),
                            ] {
                                lines.push(Outline {
                                    p,
                                    thin: true,
                                    ..Outline::default()
                                });
                            }
                        }
                        for (i, p) in p.iter().enumerate() {
                            add(*p, Look::Round, Grip::Net(i), false);
                        }
                    }
                    "pins" => {
                        for (i, p) in array(&b.warp["pins"]).iter().enumerate() {
                            let q = b.out(s, at(p, 0) + at(p, 2), at(p, 1) + at(p, 3));
                            add(q, Look::Pin, Grip::Pin(i), self.draw.pin == Some(i));
                        }
                    }
                    _ if self.draw.shape_draw && sub.work == Work::Shape => {}
                    _ => {
                        for hy in -1..=1i8 {
                            for hx in -1..=1i8 {
                                let corner = hx != 0 && hy != 0;
                                if hx == 0 && hy == 0 || sub.work == Work::Image && !corner {
                                    continue;
                                }
                                let u = (f64::from(hx) + 1.) / 2.;
                                let p = b.out(s, u, (f64::from(hy) + 1.) / 2.);
                                add(p, Look::Square, Grip::Size(hx, hy), false);
                            }
                        }
                        // The one that turns stands above, or inside where
                        // there is no room.
                        let top = b.out(s, 0.5, 0.);
                        let up = turn([0., -28.], b.angle);
                        let mut q = [top[0] + up[0], top[1] + up[1]];
                        if (0..2).any(|k| q[k] < 8. || q[k] > s[k] - 8.) {
                            q = std::array::from_fn(|k| {
                                top[k].clamp(8., (s[k] - 8.).max(8.)) - up[k]
                            });
                        }
                        lines.push(Outline {
                            p: vec![top, q],
                            ..Outline::default()
                        });
                        add(q, Look::Turn, Grip::Turn, false);
                    }
                }
            }
            Work::Pen => {
                let Some(b) = self.frame_of(sub) else {
                    return (out, lines);
                };
                for (n, part) in array(&v["paths"]).iter().enumerate() {
                    let mut p = Vec::new();
                    for (a, c, _) in pieces(part) {
                        let steps = if curved(&a) || curved(&c) { 16 } else { 1 };
                        for i in 0..=steps {
                            let q = on_curve(&a, &c, f64::from(i) / f64::from(steps));
                            let [u, w] = b.mirrored(q);
                            p.push(b.out(s, u, w));
                        }
                    }
                    if !p.is_empty() {
                        lines.push(Outline {
                            p,
                            ..Outline::default()
                        });
                    }
                    for (i, k) in array(&part["points"]).iter().map(knot).enumerate() {
                        let on = self.draw.knot == Some((n, i));
                        if on && curved(&k) {
                            for ear in [1, 2] {
                                let q = b.knot(s, &k, ear);
                                lines.push(Outline {
                                    p: vec![b.knot(s, &k, 0), q],
                                    thin: true,
                                    ..Outline::default()
                                });
                                add(q, Look::Round, Grip::Ear(n, i, ear), false);
                            }
                        }
                        add(b.knot(s, &k, 0), Look::Knot, Grip::Knot(n, i), on);
                    }
                }
            }
            Work::Puppet => {
                for (i, p) in array(&v["pins"]).iter().enumerate() {
                    let q = [(at(p, 0) + at(p, 2)) * s[0], (at(p, 1) + at(p, 3)) * s[1]];
                    add(q, Look::Pin, Grip::Pin(i), self.draw.pin == Some(i));
                }
            }
            Work::Perspective => {
                let side = if self.draw.quad_from { "from" } else { "to" };
                for (n, q) in array(&v["quads"]).iter().enumerate() {
                    let on = n == self.draw.quad;
                    let pts: [P; 4] = std::array::from_fn(|i| pair(&q[side][i]));
                    let show = |p: P| [p[0] * s[0], p[1] * s[1]];
                    lines.push(Outline {
                        p: pts.map(show).to_vec(),
                        closed: true,
                        thin: !on,
                        shade: false,
                    });
                    if on && let Some(map) = square_to(pts) {
                        for k in [0.25, 0.5, 0.75] {
                            for p in [[map(k, 0.), map(k, 1.)], [map(0., k), map(1., k)]] {
                                lines.push(Outline {
                                    p: p.map(show).to_vec(),
                                    thin: true,
                                    ..Outline::default()
                                });
                            }
                        }
                    }
                    for (i, p) in pts.iter().enumerate() {
                        add(show(*p), Look::Square, Grip::Quad(n, i), on);
                    }
                }
            }
            Work::Liquify if self.draw.grip == "face" => {
                let f = &v["faces"][self.draw.face];
                if !f.is_object() {
                    return (out, lines);
                }
                let place = |u: f64, w: f64| face_out(f, s, [u, w]);
                lines.push(Outline {
                    p: (0..48)
                        .map(|i| {
                            let (y, x) = (f64::from(i) / 48. * std::f64::consts::TAU).sin_cos();
                            place(x, y)
                        })
                        .collect(),
                    closed: true,
                    ..Outline::default()
                });
                add(place(1., 0.), Look::Square, Grip::FaceWide, false);
                add(place(-1., 0.), Look::Square, Grip::FaceWide, false);
                add(place(0., 1.), Look::Square, Grip::FaceTall, false);
                add(place(0., -1.), Look::Turn, Grip::FaceTurn, false);
                for (i, (k, p)) in FACE.iter().enumerate() {
                    let own = &f["points"][*k];
                    let q = if own.is_array() {
                        [at(own, 0) * s[0], at(own, 1) * s[1]]
                    } else {
                        place(p[0], p[1])
                    };
                    add(q, Look::Eye, Grip::FacePoint(i), false);
                }
            }
            _ => {}
        }
        (out, lines)
    }

    /// Small points are drawn inside the photo even when they lie beyond it.
    fn shown_at(&self, g: &Handle) -> P {
        let s = self.stage_size();
        if matches!(g.look, Look::Square | Look::Turn) {
            std::array::from_fn(|k| g.at[k].clamp(7., (s[k] - 7.).max(7.)))
        } else {
            g.at
        }
    }

    fn grab(&mut self, ev: &MouseDownEvent, p: P) -> bool {
        let found = self
            .grips()
            .0
            .into_iter()
            .map(|g| {
                // The smaller ones win where two lie together.
                let more = matches!(g.look, Look::Round | Look::Eye);
                let d = apart(self.shown_at(&g), p) - if more { 2. } else { 0. };
                (d, g)
            })
            .filter(|(d, _)| *d < 11.)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, g)) = found else { return false };
        let sub = self.subject();
        self.draw.drag = Some(Drag::Grip {
            grip: g.grip,
            sub,
            press: p,
            from: g.at,
            old: sub.map_or(V::Null, |s| self.spot(s.at).clone()),
            frame: sub.and_then(|s| self.frame_of(s)),
            moved: false,
            alt: ev.modifiers.alt,
            double: ev.click_count == 2,
        });
        true
    }

    /// Moves a grip to `p`, given the values and the box it started from.
    fn move_grip(
        &mut self,
        grip: Grip,
        sub: Option<Subject>,
        old: &V,
        b: Option<&Frame>,
        (from, p): (P, P),
        m: Modifiers,
    ) {
        let s = self.stage_size();
        if let Grip::CropQuad(i) = grip {
            let [l, t, r, d] = self.crop_now().map(f64::from);
            let q = [
                r4(((p[0] / s[0] - l) / (r - l).max(1e-6)).clamp(0., 1.)),
                r4(((p[1] / s[1] - t) / (d - t).max(1e-6)).clamp(0., 1.)),
            ];
            if let Some(e) = &mut self.photo {
                e.edits["cropQuad"][i] = json!(q);
            }
            return;
        }
        let Some(sub) = sub else { return };
        let quad_from = self.draw.quad_from;
        let face = self.draw.face;
        if let Grip::Pin(i) = grip {
            self.draw.pin = Some(i);
        }
        if let Grip::Knot(n, i) = grip {
            self.draw.knot = Some((n, i));
        }
        let Some(v) = self.spot_mut(sub.at) else {
            return;
        };
        let offset = |q: P, u: P| {
            json!([
                r4((q[0] - u[0]).clamp(-4., 4.)),
                r4((q[1] - u[1]).clamp(-4., 4.))
            ])
        };
        match (grip, b) {
            (Grip::Corner(i), Some(b)) => {
                let w = walk(v, "warp");
                if !w["corners"].is_array() {
                    w["corners"] = json!([[0, 0], [0, 0], [0, 0], [0, 0]]);
                }
                w["corners"][i] = offset(b.unit(s, p), UNIT[i]);
            }
            (Grip::Net(i), Some(b)) => {
                let w = walk(v, "warp");
                if !w["net"].is_array() {
                    w["net"] = json!(vec![[0, 0]; 16]);
                }
                w["net"][i] = offset(b.unit(s, p), [(i % 4) as f64 / 3., (i / 4) as f64 / 3.]);
            }
            (Grip::Pin(i), b) => {
                let (q, home) = match b {
                    Some(b) => (b.unit(s, p), walk(v, "warp")),
                    None => ([p[0] / s[0], p[1] / s[1]], v),
                };
                let pin = &mut home["pins"][i];
                if pin.is_array() {
                    let by = offset(q, pair(pin));
                    pin[2] = by[0].clone();
                    pin[3] = by[1].clone();
                }
            }
            (Grip::Size(hx, hy), Some(b)) => {
                let corner = hx != 0 && hy != 0;
                let keep = corner
                    && match sub.work {
                        Work::Image => true,
                        Work::Shape | Work::Free => m.shift,
                        _ => !m.shift,
                    };
                let n = resized(b, s, (hx, hy), p, m.alt, keep);
                put_frame(sub.work, v, old, b, &n, s);
            }
            (Grip::Turn, Some(b)) => {
                let mid = [b.mid[0] * s[0], b.mid[1] * s[1]];
                let way = |q: P| (q[1] - mid[1]).atan2(q[0] - mid[0]).to_degrees();
                let mut a = b.angle + way(p) - way(from);
                let step = if m.shift { 15. } else { 45. };
                let near = (a / step).round() * step;
                if m.shift || (a - near).abs() < 1.2 {
                    a = near;
                }
                let n = Frame {
                    angle: a,
                    ..b.clone()
                };
                put_frame(sub.work, v, old, b, &n, s);
            }
            (Grip::Knot(n, i), Some(b)) => {
                let slot = &mut v["paths"][n]["points"][i];
                if slot.is_array() {
                    let mut k = knot(slot);
                    let q = b.pen(s, p);
                    k[0] = q[0];
                    k[1] = q[1];
                    *slot = knot_json(&k);
                }
            }
            (Grip::Ear(n, i, ear), Some(b)) => {
                let slot = &mut v["paths"][n]["points"][i];
                if slot.is_array() {
                    let mut k = knot(slot);
                    let q = b.pen(s, p);
                    let d = [q[0] - k[0], q[1] - k[1]];
                    let even = (k[2] + k[4]).abs() + (k[3] + k[5]).abs() < 0.002;
                    k[2 * ear] = d[0];
                    k[2 * ear + 1] = d[1];
                    if even && !m.alt {
                        let other = if ear == 1 { 4 } else { 2 };
                        k[other] = -d[0];
                        k[other + 1] = -d[1];
                    }
                    *slot = knot_json(&k);
                }
            }
            (Grip::Quad(n, i), _) => {
                let to = json!([
                    r4((p[0] / s[0]).clamp(-1., 2.)),
                    r4((p[1] / s[1]).clamp(-1., 2.))
                ]);
                let q = &mut v["quads"][n];
                if quad_from {
                    let same = q["from"][i] == q["to"][i];
                    q["from"][i] = to.clone();
                    if same {
                        q["to"][i] = to;
                    }
                } else {
                    q["to"][i] = to;
                }
            }
            (g @ (Grip::FaceWide | Grip::FaceTall | Grip::FaceTurn | Grip::FacePoint(_)), _) => {
                let old = &old["faces"][face];
                let f = &mut v["faces"][face];
                let mid = [num(old, "x", 0.5) * s[0], num(old, "y", 0.5) * s[1]];
                let d = [p[0] - mid[0], p[1] - mid[1]];
                let q = turn(d, -num(old, "angle", 0.));
                let wide = |v: f64, k: usize| json!(r4((v.abs() * 2. / s[k]).clamp(0.02, 2.)));
                match g {
                    Grip::FaceWide => f["w"] = wide(q[0], 0),
                    Grip::FaceTall => f["h"] = wide(q[1], 1),
                    Grip::FaceTurn => {
                        f["angle"] = json!(r1(upright(d[1].atan2(d[0]).to_degrees() + 90.)));
                        f["h"] = wide(d[0].hypot(d[1]), 1);
                    }
                    Grip::FacePoint(i) => {
                        walk(f, "points")[FACE[i].0] = json!([r4(p[0] / s[0]), r4(p[1] / s[1])]);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// A press on a grip that did not move it.
    fn tap_grip(
        &mut self,
        grip: Grip,
        (alt, double): (bool, bool),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match grip {
            Grip::Pin(i) => {
                self.draw.pin = Some(i);
                if alt {
                    self.remove_pin(window, cx);
                }
            }
            Grip::Quad(n, _) => self.draw.quad = n,
            Grip::Knot(n, i) => {
                self.draw.knot = Some((n, i));
                if alt {
                    return self.pen_action("remove", window, cx);
                }
                let Some(at) = self.pen_section() else { return };
                let paths = array(&self.spot(at)["paths"]);
                let part = &paths[n];
                let points: Vec<Knot> = array(&part["points"]).iter().map(knot).collect();
                let m = points.len();
                if double {
                    // A corner becomes a curve along its neighbours, and back.
                    let mut k = points[i];
                    if curved(&k) {
                        k[2..].fill(0.);
                    } else {
                        let (a, c) = (points[(i + m - 1) % m], points[(i + 1) % m]);
                        let d = [(c[0] - a[0]) * 0.2, (c[1] - a[1]) * 0.2];
                        k[2..].copy_from_slice(&[-d[0], -d[1], d[0], d[1]]);
                    }
                    self.begin();
                    if let Some(v) = self.spot_mut(at) {
                        v["paths"][n]["points"][i] = knot_json(&k);
                    }
                    self.commit("角と曲線");
                } else if i == 0 && n + 1 == paths.len() && part["closed"] != true && m > 2 {
                    self.draw.knot = None;
                    self.begin();
                    if let Some(v) = self.spot_mut(at) {
                        v["paths"][n]["closed"] = json!(true);
                    }
                    self.commit("線を閉じる");
                }
            }
            _ => {}
        }
        self.sync_sliders(window, cx);
    }

    // ----- pointer ------------------------------------------------------------

    /// A press on the photo. True when it belongs to something of this file.
    pub(super) fn draw_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.photo.is_none() || self.frame.is_none() || self.show_before {
            return false;
        }
        let p = self.on_stage(ev.position);
        let done = match self.tool {
            Tool::Crop => self.frame_down(ev, p),
            Tool::Info if !self.draw.note_tool.is_empty() => {
                self.note_down(p, window, cx);
                true
            }
            Tool::Mask => self.layer_down(ev, p, window, cx),
            _ => false,
        };
        if done {
            cx.notify();
        }
        done
    }

    fn layer_down(
        &mut self,
        ev: &MouseDownEvent,
        p: P,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let s = self.stage_size();
        let Some(sub) = self.subject() else {
            let l = self.current_layer();
            if l["locked"] == true && self.on_content() {
                self.toast("このレイヤーはロックされています");
                return true;
            }
            return false;
        };
        if sub.work == Work::Paint {
            self.paint_down(ev, p);
            return true;
        }
        if self.grab(ev, p) {
            return true;
        }
        match sub.work {
            Work::Pen => self.pen_down(sub, p),
            Work::Liquify if self.draw.grip == "face" => {
                let old = self.spot("face").clone();
                if old.is_object() {
                    self.begin();
                    self.draw.drag = Some(Drag::Face { press: p, old });
                }
            }
            Work::Liquify => self.push_down(p, cx),
            Work::Puppet => self.pin_down("reshape".into(), None, [p[0] / s[0], p[1] / s[1]]),
            Work::Perspective => {
                let n = array(&self.spot("reshape")["quads"]).len();
                if n == 0 || self.draw.quad_draw {
                    if n >= 6 {
                        self.toast("面は 6 つまでです");
                    } else {
                        self.draw.area = vec![p];
                        self.draw.drag = Some(Drag::Quad { press: p });
                    }
                }
            }
            _ => {
                let Some(b) = self.frame_of(sub) else {
                    return true;
                };
                if sub.work == Work::Shape && self.draw.shape_draw {
                    self.begin();
                    self.draw.drag = Some(Drag::Shape { sub, press: p });
                    return true;
                }
                if self.draw.grip == "pins" {
                    let q = b.unit(s, p);
                    self.pin_down(format!("{}.warp", sub.at), Some(b), q);
                    return true;
                }
                let q = b.unit(s, p);
                if self.draw.grip.is_empty() && q.iter().all(|v| (0. ..=1.).contains(v)) {
                    if sub.work == Work::Text && ev.click_count == 2 {
                        self.focus_words(sub.at, window, cx);
                        window.prevent_default();
                        return true;
                    }
                    self.begin();
                    self.draw.drag = Some(Drag::Move {
                        sub,
                        press: p,
                        old: self.spot(sub.at).clone(),
                        frame: b,
                    });
                }
            }
        }
        true
    }

    pub(super) fn draw_busy(&self) -> bool {
        self.draw.drag.is_some()
    }

    pub(super) fn draw_move(
        &mut self,
        pos: Point<Pixels>,
        m: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut drag) = self.draw.drag.take() else {
            return;
        };
        let p = self.on_stage(pos);
        let s = self.stage_size();
        let mut live = false;
        match &mut drag {
            Drag::Grip {
                grip,
                sub,
                press,
                from,
                old,
                frame,
                moved,
                ..
            } => {
                if !*moved && apart(p, *press) >= 3. {
                    *moved = true;
                    self.begin();
                }
                if *moved {
                    let to = [p[0] - press[0] + from[0], p[1] - press[1] + from[1]];
                    self.move_grip(*grip, *sub, old, frame.as_ref(), (*from, to), m);
                    live = *grip != Grip::CropQuad(0) && self.tool != Tool::Crop;
                }
            }
            Drag::Move {
                sub,
                press,
                old,
                frame,
            } => {
                let mut d = [p[0] - press[0], p[1] - press[1]];
                if m.shift {
                    d[usize::from(d[0].abs() > d[1].abs())] = 0.;
                }
                let mut n = frame.clone();
                self.draw.snap = [false; 2];
                for k in 0..2 {
                    n.mid[k] += d[k] / s[k];
                    // The middle of the photo holds on to the box a little.
                    if !m.control && !m.platform && (n.mid[k] - 0.5).abs() * s[k] < 5. {
                        n.mid[k] = 0.5;
                        self.draw.snap[k] = true;
                    }
                }
                if let Some(v) = self.spot_mut(sub.at) {
                    put_frame(sub.work, v, old, frame, &n, s);
                }
                live = true;
            }
            Drag::Pin { home, frame } => {
                let q = match frame {
                    Some(b) => b.unit(s, p),
                    None => [p[0] / s[0], p[1] / s[1]],
                };
                let i = self.draw.pin.unwrap_or(0);
                if let Some(v) = self.spot_mut(home)
                    && v["pins"][i].is_array()
                {
                    let pin = &mut v["pins"][i];
                    let a = pair(pin);
                    pin[2] = json!(r4((q[0] - a[0]).clamp(-4., 4.)));
                    pin[3] = json!(r4((q[1] - a[1]).clamp(-4., 4.)));
                }
                live = true;
            }
            Drag::Knot {
                sub,
                frame,
                at: (n, i),
                press,
                moves,
            } => {
                let q = frame.pen(s, p);
                if let Some(v) = self.spot_mut(sub.at) {
                    let slot = &mut v["paths"][*n]["points"][*i];
                    let mut k = knot(slot);
                    if *moves {
                        k[0] = q[0];
                        k[1] = q[1];
                        live = true;
                    } else if curved(&k) || apart(p, *press) >= 4. {
                        let d = [q[0] - k[0], q[1] - k[1]];
                        k[2..].copy_from_slice(&[-d[0], -d[1], d[0], d[1]]);
                        live = true;
                    }
                    *slot = knot_json(&k);
                }
            }
            Drag::Shape { sub, press } => {
                let at = sub.at;
                live = self.drag_shape(at, *press, p, m.shift);
            }
            Drag::Face { press, old } => {
                let d = [(p[0] - press[0]) / s[0], (p[1] - press[1]) / s[1]];
                if let Some(f) = self.spot_mut("face") {
                    f["x"] = json!(r4((num(old, "x", 0.5) + d[0]).clamp(-1., 2.)));
                    f["y"] = json!(r4((num(old, "y", 0.5) + d[1]).clamp(-1., 2.)));
                    for (k, q) in old["points"].as_object().into_iter().flatten() {
                        f["points"][k] = json!([r4(at(q, 0) + d[0]), r4(at(q, 1) + d[1])]);
                    }
                }
                live = true;
            }
            Drag::Quad { press } => {
                self.draw.area = vec![*press, [p[0], press[1]], p, [press[0], p[1]]];
            }
            Drag::Line { press, ruler } => {
                let mut to = p;
                if m.shift && !*ruler {
                    let d = [p[0] - press[0], p[1] - press[1]];
                    let step = std::f64::consts::FRAC_PI_4;
                    let a = (d[1].atan2(d[0]) / step).round() * step;
                    let len = d[0].hypot(d[1]);
                    to = [press[0] + a.cos() * len, press[1] + a.sin() * len];
                }
                self.draw.line = Some([*press, to]);
            }
            Drag::Patch { press } => {
                self.draw.area_by = Some([p[0] - press[0], p[1] - press[1]]);
            }
            Drag::Outline => {
                let far = self.draw.area.last().is_none_or(|q| apart(p, *q) >= 2.);
                if far && self.draw.area.len() < 1500 {
                    self.draw.area.push(p);
                }
            }
            Drag::Stroke {
                live: shown,
                from: start,
            } => {
                let q = self.parts(p);
                let list = if *shown {
                    self.spot_mut("paint")
                        .and_then(|v| v["strokes"].as_array_mut()?.last_mut())
                } else {
                    self.draw.trail.as_mut()
                };
                if let Some(list) = list.and_then(|v| v["p"].as_array_mut()) {
                    if m.shift {
                        list.truncate(*start);
                        list.push(json!(q));
                    } else if list.len() < 4000
                        && list.last().is_none_or(|a| apart(pair(a), q) > 0.0015)
                    {
                        list.push(json!(q));
                    }
                }
                live = *shown;
            }
            Drag::Push => {
                let q = self.parts(p);
                if let Some(list) = self
                    .spot_mut("reshape")
                    .and_then(|v| v["strokes"].as_array_mut()?.last_mut())
                    .and_then(|v| v["p"].as_array_mut())
                    && list.len() < 4000
                    && list.last().is_none_or(|a| apart(pair(a), q) > 0.002)
                {
                    list.push(json!(q));
                    live = true;
                }
            }
            Drag::Keep => {
                let q = self.parts(p);
                if let Some(list) = self
                    .spot_mut("scale")
                    .and_then(|v| v["keep"].as_array_mut()?.last_mut())
                    .and_then(|v| v["p"].as_array_mut())
                    && list.len() < 4000
                {
                    list.push(json!(q));
                }
            }
            Drag::Measure => {
                if let Some(n) = &mut self.draw.measure {
                    n["x2"] = json!(r4((p[0] / s[0]).clamp(0., 1.)));
                    n["y2"] = json!(r4((p[1] / s[1]).clamp(0., 1.)));
                }
            }
        }
        self.draw.drag = Some(drag);
        if live {
            self.sync_sliders(window, cx);
            self.send_render(Want::Live);
        }
        cx.notify();
    }

    pub(super) fn draw_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.draw.drag.take() else {
            return;
        };
        self.draw.held += 1;
        self.draw.snap = [false; 2];
        let s = self.stage_size();
        match drag {
            Drag::Grip {
                grip,
                moved,
                alt,
                double,
                ..
            } => {
                if moved {
                    self.commit("写真上で調整");
                } else {
                    self.tap_grip(grip, (alt, double), window, cx);
                }
            }
            Drag::Move { .. } => self.commit("移動"),
            Drag::Pin { .. } => self.commit("ピン"),
            Drag::Knot { .. } => self.commit("点を追加"),
            Drag::Shape { .. } => {
                self.draw.shape_draw = false;
                self.commit("図形を描く");
            }
            Drag::Face { .. } => self.commit("顔の位置"),
            Drag::Quad { press } => {
                let q = std::mem::take(&mut self.draw.area);
                if q.len() == 4 && (0..2).all(|k| (q[2][k] - press[k]).abs() >= 12.) {
                    let side = |k: usize| {
                        let (a, b) = (press[k].min(q[2][k]), press[k].max(q[2][k]));
                        (r4(a / s[k]), r4(b / s[k]))
                    };
                    let ((l, r), (t, b)) = (side(0), side(1));
                    let from = json!([[l, t], [r, t], [r, b], [l, b]]);
                    self.begin();
                    let mut n = 0;
                    if let Some(v) = self.spot_mut("reshape") {
                        let list = list_of(v, "quads");
                        list.push(json!({"from": from, "to": from}));
                        n = list.len() - 1;
                    }
                    self.draw.quad = n;
                    self.draw.quad_draw = false;
                    self.draw.quad_from = true;
                    self.commit("面を追加");
                }
            }
            Drag::Line { ruler, .. } => {
                let line = self.draw.line.take();
                self.draw.ruler = false;
                if let Some([a, b]) = line {
                    if ruler && apart(a, b) >= 12. {
                        let mut d = (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees();
                        d -= (d / 90.).round() * 90.;
                        let now = f64::from(self.value("angle", 0.));
                        self.patch("傾きを直す", window, cx, |e| {
                            e.insert("angle".into(), json!(r1((now - d).clamp(-45., 45.))));
                        });
                    } else if !ruler && apart(a, b) >= 4. {
                        let p = [self.parts(a), self.parts(b)];
                        let stroke = self.new_stroke(json!(p));
                        self.put_stroke(stroke);
                    }
                }
            }
            Drag::Patch { .. } => {
                if let Some(by) = self.draw.area_by.take()
                    && by[0].hypot(by[1]) >= 4.
                {
                    let area = std::mem::take(&mut self.draw.area);
                    let p: Vec<P> = area.into_iter().map(|p| self.parts(p)).collect();
                    let mut stroke = self.new_stroke(json!(p));
                    stroke["to"] = json!([r4(by[0] / s[0]), r4(by[1] / s[1])]);
                    self.put_stroke(stroke);
                }
            }
            Drag::Outline => {
                if self.draw.area.len() < 4 {
                    self.draw.area.clear();
                } else if self.draw.tool().way == "area" {
                    let area = std::mem::take(&mut self.draw.area);
                    let p: Vec<P> = area.into_iter().map(|p| self.parts(p)).collect();
                    let stroke = self.new_stroke(json!(p));
                    self.put_stroke(stroke);
                }
            }
            Drag::Stroke { live, .. } => {
                let stroke = if live { None } else { self.draw.trail.clone() };
                let list = match &stroke {
                    Some(s) => &s["p"],
                    None => &array(&self.spot("paint")["strokes"])
                        .last()
                        .unwrap_or(&V::Null)["p"],
                };
                self.draw.last_point = array(list).last().map(pair);
                if self.draw.tool().way == "source" && self.draw.loose() {
                    self.draw.src_offset = None;
                }
                match stroke {
                    Some(stroke) => {
                        self.put_stroke(stroke);
                        self.draw.trail_until = self.render_seq;
                    }
                    None => self.commit(self.draw.tool().name),
                }
            }
            Drag::Push => {
                let push = self.draw.push();
                let name = DRAW.push.iter().find(|t| t.0 == push);
                self.commit(name.map_or("ゆがみ", |t| t.2));
            }
            Drag::Keep => self.commit("残す所"),
            Drag::Measure => {
                if let Some(n) = self.draw.measure.take()
                    && (num(&n, "x2", 0.) - num(&n, "x", 0.))
                        .hypot(num(&n, "y2", 0.) - num(&n, "y", 0.))
                        > 0.005
                {
                    self.add_note("ものさし", n, window, cx);
                }
            }
        }
        self.sync_sliders(window, cx);
        cx.notify();
    }

    fn pin_down(&mut self, home: String, b: Option<Frame>, q: P) {
        let s = self.stage_size();
        let scale = b
            .as_ref()
            .map_or(s, |b| [b.size[0] * s[0], b.size[1] * s[1]]);
        let old = self.spot(&home);
        let n = array(&old["pins"]).len();
        if n >= 40 {
            self.toast("ピンは 40 本までです");
            return;
        }
        let pin = new_pin(old, scale, q);
        self.begin();
        if let Some(v) = self.spot_mut(&home) {
            list_of(v, "pins").push(pin);
        }
        self.draw.pin = Some(n);
        self.draw.drag = Some(Drag::Pin { home, frame: b });
    }

    /// Draws a shape from where the pointer was pressed to where it is.
    fn drag_shape(&mut self, at: &str, a: P, p: P, shift: bool) -> bool {
        let s = self.stage_size();
        let Some(v) = self.spot_mut(at) else {
            return false;
        };
        let mut d = [p[0] - a[0], p[1] - a[1]];
        let kind = v["type"].as_str().unwrap_or("rect").to_owned();
        if matches!(kind.as_str(), "line" | "arrow") {
            let len = d[0].hypot(d[1]);
            let mut angle = d[1].atan2(d[0]).to_degrees();
            if shift {
                angle = (angle / 45.).round() * 45.;
            }
            v["w"] = json!(r4(len.max(3.) / s[0]));
            v["h"] = json!(if kind == "line" {
                0.01
            } else {
                r4((len * 0.3 / s[1]).max(0.03))
            });
            v["angle"] = json!(r1(angle));
        } else {
            if shift {
                let m = d[0].abs().max(d[1].abs());
                d = d.map(|v| if v < 0. { -m } else { m });
            }
            if d.iter().any(|v| v.abs() < 3.) {
                return false;
            }
            v["w"] = json!(r4(d[0].abs() / s[0]));
            v["h"] = json!(r4(d[1].abs() / s[1]));
            v["angle"] = json!(0);
        }
        v["x"] = json!(r4((a[0] + d[0] / 2.) / s[0]));
        v["y"] = json!(r4((a[1] + d[1] / 2.) / s[1]));
        true
    }

    fn pen_down(&mut self, sub: Subject, p: P) {
        let s = self.stage_size();
        let Some(b) = self.frame_of(sub) else { return };
        let paths = array(&self.spot(sub.at)["paths"]).to_vec();
        // On a line that is already there: a new point between two others.
        for (n, part) in paths.iter().enumerate() {
            for (mut a, mut c, i) in pieces(part) {
                let hit = (1..24).map(|k| f64::from(k) / 24.).find(|t| {
                    let [u, v] = b.mirrored(on_curve(&a, &c, *t));
                    apart(b.out(s, u, v), p) < 5.
                });
                let Some(t) = hit else { continue };
                let fresh = split(&mut a, &mut c, t);
                self.begin();
                if let Some(v) = self.spot_mut(sub.at) {
                    let list = list_of(&mut v["paths"][n], "points");
                    let m = list.len();
                    list[i] = knot_json(&a);
                    list[(i + 1) % m] = knot_json(&c);
                    list.insert(i + 1, knot_json(&fresh));
                }
                self.draw.knot = Some((n, i + 1));
                self.draw.drag = Some(Drag::Knot {
                    sub,
                    frame: b,
                    at: (n, i + 1),
                    press: p,
                    moves: true,
                });
                return;
            }
        }
        let fresh = paths.last().is_none_or(|p| p["closed"] == true);
        if fresh && paths.len() >= 40 {
            self.toast("線は 40 本までです");
            return;
        }
        let at = b.pen(s, p).map(r4);
        self.begin();
        let mut place = (0, 0);
        if let Some(v) = self.spot_mut(sub.at) {
            let paths = list_of(v, "paths");
            if fresh {
                paths.push(json!({"closed": false, "points": []}));
            }
            let n = paths.len() - 1;
            let list = list_of(&mut paths[n], "points");
            if list.len() >= 2000 {
                return;
            }
            list.push(json!(at));
            place = (n, list.len() - 1);
        }
        self.draw.knot = Some(place);
        self.draw.drag = Some(Drag::Knot {
            sub,
            frame: b,
            at: place,
            press: p,
            moves: false,
        });
    }

    /// The buttons under the pen, and its keys.
    pub(super) fn pen_action(
        &mut self,
        id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.pen_section() else { return };
        let mut paths = array(&self.spot(at)["paths"]).to_vec();
        let Some(last) = paths.last_mut() else { return };
        let count = array(&last["points"]).len();
        match id {
            "remove" => {
                let knot = self.draw.knot.filter(|(n, i)| {
                    paths
                        .get(*n)
                        .is_some_and(|p| array(&p["points"]).len() > *i)
                });
                let Some((n, i)) = knot else {
                    self.toast("削除する点をクリックして選んでください");
                    cx.notify();
                    return;
                };
                let list = list_of(&mut paths[n], "points");
                list.remove(i);
                let left = list.len();
                if left == 0 {
                    paths.remove(n);
                } else if left < 3 {
                    paths[n]["closed"] = json!(false);
                }
            }
            "undo" => {
                if last["closed"] == true {
                    last["closed"] = json!(false);
                } else {
                    list_of(last, "points").pop();
                }
                if array(&last["points"]).is_empty() {
                    paths.pop();
                }
            }
            "close" if count < 3 => {
                self.toast("3 点以上あると閉じられます");
                cx.notify();
                return;
            }
            "close" => last["closed"] = json!(true),
            "next" if count < 2 => return,
            "next" => paths.push(json!({"closed": false, "points": []})),
            _ => paths.clear(),
        }
        self.draw.knot = None;
        self.begin();
        if let Some(v) = self.spot_mut(at) {
            v["paths"] = json!(paths);
        }
        self.commit("ペン");
        self.sync_sliders(window, cx);
        cx.notify();
    }

    pub(super) fn fit_pen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.pen_section() else { return };
        let s = self.stage_size();
        let mut v = self.spot(at).clone();
        let b = frame(&v, 0.4, 0.3);
        if fit_path(&mut v, &b, s) {
            self.begin();
            if let Some(slot) = self.spot_mut(at) {
                *slot = v;
            }
            self.commit("ペン");
            self.sync_sliders(window, cx);
        }
    }

    // ----- brushes ------------------------------------------------------------

    fn new_stroke(&self, p: V) -> V {
        let t = self.draw.tool();
        let take = |list: &[Param], from: &V, to: &mut V| {
            for q in list.iter().filter(|q| q.shown(from)) {
                let v = match &from[q.key()] {
                    V::Null => q.default(),
                    v => v.clone(),
                };
                if !v.is_null() {
                    to[q.key()] = v;
                }
            }
        };
        let mut s = json!({"tool": t.id, "p": p});
        take(&t.params, self.draw.values(), &mut s);
        take(&t.more, self.draw.values(), &mut s);
        if !t.ink.is_empty() {
            let mut ink = json!({});
            take(&t.ink, self.draw.ink(), &mut ink);
            s["ink"] = ink;
        }
        if matches!(t.id, "brush" | "erase" | "art" | "mixer") {
            s["seed"] = json!(chance());
        }
        s
    }

    fn put_stroke(&mut self, stroke: V) {
        self.begin();
        if let Some(v) = self.spot_mut("paint") {
            list_of(v, "strokes").push(stroke);
        }
        self.commit(self.draw.tool().name);
    }

    /// A round tip without scatter, which the screen can show by itself.
    fn plain_tip(&self) -> bool {
        let v = self.draw.values();
        let spread = [
            "spacing",
            "scatter",
            "sizeJitter",
            "angleJitter",
            "mixJitter",
            "hueJitter",
            "satJitter",
            "lightJitter",
        ];
        spread.iter().all(|k| num(v, k, 0.) == 0.)
            && v["tip"].as_str().unwrap_or("round") == "round"
            && num(v, "round", 100.) == 100.
    }

    fn paint_down(&mut self, ev: &MouseDownEvent, p: P) {
        let t: &Brush = self.draw.tool();
        let at = self.parts(p);
        if array(&self.spot("paint")["strokes"]).len() >= 600 {
            self.toast(
                "1 枚のレイヤーに描けるのは 600 回までです。新しいレイヤーを追加してください。",
            );
            return;
        }
        match t.way {
            "source" => {
                if self.draw.src_pick || ev.modifiers.alt {
                    self.draw.source = Some(at);
                    self.draw.src_pick = false;
                    self.draw.src_offset = None;
                    return;
                }
                let Some(from) = self.draw.source else {
                    self.toast("先にコピー元を決めてください（Alt を押しながらクリック、または「コピー元を指定」）");
                    return;
                };
                if self.draw.loose() || self.draw.src_offset.is_none() {
                    self.draw.src_offset = Some([r4(from[0] - at[0]), r4(from[1] - at[1])]);
                }
            }
            "point" => {
                let stroke = self.new_stroke(json!([at]));
                return self.put_stroke(stroke);
            }
            "line" => {
                self.draw.line = Some([p, p]);
                self.draw.drag = Some(Drag::Line {
                    press: p,
                    ruler: false,
                });
                return;
            }
            "patch" if self.draw.area.len() > 3 && inside(&self.draw.area, p) => {
                self.draw.drag = Some(Drag::Patch { press: p });
                return;
            }
            "patch" | "area" => {
                self.draw.area = vec![p];
                self.draw.drag = Some(Drag::Outline);
                return;
            }
            _ => {}
        }
        // Along the pointer. Plain colours are shown at once; what needs the
        // photo below is developed while drawing.
        let mut points = Vec::new();
        if ev.modifiers.shift {
            points.extend(self.draw.last_point);
        }
        points.push(at);
        let start = points.len().min(1);
        let mut stroke = self.new_stroke(json!(points));
        if let Some(by) = self.draw.src_offset.filter(|_| t.way == "source") {
            stroke["src"] = json!(by);
        }
        let quick = matches!(t.id, "brush" | "pencil" | "erase") && self.plain_tip();
        let slow = matches!(t.id, "spot" | "heal" | "art");
        let live = !quick && !slow;
        self.draw.trail_until = u64::MAX;
        if live {
            self.draw.trail = None;
            self.begin();
            if let Some(v) = self.spot_mut("paint") {
                list_of(v, "strokes").push(stroke);
            }
            self.send_render(Want::Live);
        } else {
            self.draw.trail = Some(stroke);
        }
        self.draw.drag = Some(Drag::Stroke { live, from: start });
    }

    fn push_down(&mut self, p: P, cx: &mut Context<Self>) {
        if array(&self.spot("reshape")["strokes"]).len() >= 400 {
            self.toast("ブラシは 400 回までです。新しいレイヤーを追加してください。");
            return;
        }
        let tool = self.draw.push();
        let stroke = json!({"tool": tool, "p": [self.parts(p)],
            "size": self.draw.push_value("size"), "strength": self.draw.push_value("strength")});
        self.begin();
        if let Some(v) = self.spot_mut("reshape") {
            list_of(v, "strokes").push(stroke);
        }
        self.draw.drag = Some(Drag::Push);
        self.send_render(Want::Live);
        if matches!(tool, "push" | "freeze" | "thaw") {
            return;
        }
        // Held in place, these brushes go on working.
        self.draw.held += 1;
        let held = self.draw.held;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                let on = this.update(cx, |v, cx| {
                    let on = v.draw.held == held && matches!(v.draw.drag, Some(Drag::Push));
                    if on
                        && let Some(list) = v
                            .spot_mut("reshape")
                            .and_then(|v| v["strokes"].as_array_mut()?.last_mut())
                            .and_then(|v| v["p"].as_array_mut())
                        && list.len() < 3000
                        && let Some(last) = list.last().cloned()
                    {
                        list.push(last);
                        v.send_render(Want::Live);
                        cx.notify();
                    }
                    on
                });
                if !matches!(on, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// The width in points of the brush that follows the pointer, or 0. The
    /// brushes of masks and of the delete tool draw their own.
    fn brush_width(&self) -> f64 {
        let s = self.stage_size();
        let short = s[0].min(s[1]);
        if self.tool == Tool::Crop && self.draw.crop_view == "keep" {
            return f64::from(self.brush) * short;
        }
        match self.subject().map(|s| s.work) {
            Some(Work::Paint) if self.sized() => {
                self.draw.value("size").as_f64().unwrap_or(0.) * short
            }
            Some(Work::Liquify) if self.draw.grip != "face" => self.draw.push_value("size") * short,
            _ => 0.,
        }
    }
    fn sized(&self) -> bool {
        self.draw.tool().params.iter().any(|p| p.key() == "size")
    }

    /// The keys of the tools on the photo. True when the key was one.
    pub(super) fn draw_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let work = self.subject().map(|s| s.work);
        match key {
            "[" | "]" => {
                let k = if key == "[" { 1. / 1.18 } else { 1.18 };
                let part = self.masks().get(self.mask_sel).map(|m| m["kind"].clone());
                let brush = part.is_some_and(|k| k == "brush" || k == "quick");
                match work {
                    Some(Work::Paint) if self.sized() => {
                        let now = self.draw.value("size").as_f64().unwrap_or(0.05);
                        self.layer_put("tool", "size", json!(r4((now * k).clamp(0.002, 1.))));
                    }
                    Some(Work::Liquify) => {
                        let now = self.draw.push_value("size");
                        self.layer_put("liquify", "size", json!(r4((now * k).clamp(0.01, 1.))));
                    }
                    _ if self.tool == Tool::Heal
                        || self.tool == Tool::Crop && self.draw.crop_view == "keep"
                        || self.tool == Tool::Mask && !self.on_content() && brush =>
                    {
                        self.brush = (self.brush * k as f32).clamp(0.005, 0.25);
                    }
                    _ => return false,
                }
                self.sync_sliders(window, cx);
            }
            "delete" | "backspace" => match work {
                Some(Work::Pen) if self.draw.knot.is_some() => {
                    self.pen_action("remove", window, cx)
                }
                Some(_) if self.draw.pin.is_some() => self.remove_pin(window, cx),
                _ => return false,
            },
            _ => return false,
        }
        cx.notify();
        true
    }

    // ----- the crop tool and notes ----------------------------------------------

    fn frame_down(&mut self, ev: &MouseDownEvent, p: P) -> bool {
        match self.draw.crop_view {
            "keep" => {
                let mut stroke = json!({"size": self.brush, "p": [self.parts(p)]});
                if self.brush_erase {
                    stroke["erase"] = json!(true);
                }
                self.begin();
                if let Some(v) = self.spot_mut("scale") {
                    list_of(v, "keep").push(stroke);
                }
                self.draw.drag = Some(Drag::Keep);
                true
            }
            "" if self.draw.ruler => {
                self.draw.line = Some([p, p]);
                self.draw.drag = Some(Drag::Line {
                    press: p,
                    ruler: true,
                });
                true
            }
            "" => {
                let quad = self
                    .photo
                    .as_ref()
                    .is_some_and(|e| e.edits["cropQuad"].is_array());
                if quad {
                    self.grab(ev, p);
                }
                quad
            }
            _ => true,
        }
    }

    fn note_down(&mut self, p: P, window: &mut Window, cx: &mut Context<Self>) {
        let s = self.stage_size();
        let kind = self.draw.note_tool;
        let at: P = std::array::from_fn(|k| r4((p[k] / s[k]).clamp(0., 1.)));
        if kind == "ruler" {
            self.draw.measure =
                Some(json!({"kind": kind, "x": at[0], "y": at[1], "x2": at[0], "y2": at[1]}));
            self.draw.drag = Some(Drag::Measure);
            return;
        }
        let mut n = json!({"kind": kind, "x": at[0], "y": at[1]});
        if kind == "note" {
            n["text"] = json!("");
        }
        let name = DRAW.notes.iter().find(|t| t.0 == kind).map_or("", |t| t.2);
        self.add_note(name, n, window, cx);
    }

    fn add_note(&mut self, name: &str, n: V, window: &mut Window, cx: &mut Context<Self>) {
        let count = self
            .photo
            .as_ref()
            .map_or(0, |p| array(&p.edits["notes"]).len());
        if count >= 500 {
            return;
        }
        let words = n["kind"] == "note";
        self.sections.insert("notes");
        self.patch(name, window, cx, |e| {
            let a = e.entry("notes").or_insert_with(|| json!([]));
            if let Some(a) = a.as_array_mut() {
                a.push(n);
            }
        });
        if words {
            self.start_naming(Naming::Note(count), String::new(), window, cx);
            // The press itself would move the focus away from the field again.
            window.prevent_default();
        }
    }

    /// The colour of the developed photo at a note, the mean of 3 × 3 pixels.
    pub(super) fn color_at(&self, n: &V) -> Option<u32> {
        let im = self.last_rgb.as_ref()?;
        let (w, h) = (i64::from(im.width()), i64::from(im.height()));
        let place = |k: &str, n: &V, len: i64| {
            let at = (num(n, k, 0.) * (len - 1) as f64).round() as i64;
            at.clamp(1, (len - 2).max(1))
        };
        let (x, y) = (place("x", n, w), place("y", n, h));
        let mut sum = [0u32; 3];
        for (dx, dy) in (0..9).map(|i| (i % 3 - 1, i / 3 - 1)) {
            let px = im.get_pixel(
                (x + dx).clamp(0, w - 1) as u32,
                (y + dy).clamp(0, h - 1) as u32,
            );
            for c in 0..3 {
                sum[c] += u32::from(px[c]);
            }
        }
        let [r, g, b] = sum.map(|v| (v + 4) / 9);
        Some(r << 16 | g << 8 | b)
    }

    /// Length in pixels of the finished photo, and the angle against the
    /// horizon.
    pub(super) fn measured(&self, n: &V) -> (String, f64) {
        let [w, h] = self.frame_size.map(f64::from);
        let v = self.photo.as_ref().map_or(&V::Null, |p| &p.v);
        let long = num(v, "width", 0.).max(num(v, "height", 0.));
        let shown = w.max(h).max(1.);
        let k = if long > 0. { long / shown } else { 1. };
        let dx = (num(n, "x2", 0.) - num(n, "x", 0.)) * w * k;
        let dy = (num(n, "y2", 0.) - num(n, "y", 0.)) * h * k;
        (
            thousands(dx.hypot(dy).round() as u64),
            (-dy).atan2(dx).to_degrees(),
        )
    }

    // ----- drawing over the photo -------------------------------------------------

    pub(super) fn draw_overlay(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if let Some(old) = self.draw.film.take() {
            cx.drop_image(old, None);
        }
        if self.frame.is_none() || self.show_before {
            return Vec::new();
        }
        let sub = self.subject();
        let notes = self.tool == Tool::Info;
        if sub.is_none() && !notes && self.tool != Tool::Crop {
            return Vec::new();
        }
        let r = self.picture_rect();
        let s = self.stage_size();
        let show = |p: P| point(r.origin.x + px(p[0] as f32), r.origin.y + px(p[1] as f32));
        let mut ink: Vec<Ink> = Vec::new();
        // Every line has a dark edge, so it shows on any photo.
        let line = |ink: &mut Vec<Ink>, p: &[P], closed: bool, thin: bool, dash| {
            let p: Vec<Point<Pixels>> = p.iter().map(|p| show(*p)).collect();
            let (wide, slim) = if thin { (2., 0.9) } else { (3., 1.4) };
            for (width, color) in [
                (wide, rgba(0x00000077)),
                (slim, rgba(if thin { 0xffffffa0 } else { 0xffffffff })),
            ] {
                ink.push(Ink::Path {
                    p: p.clone(),
                    closed,
                    width,
                    color: color.into(),
                    dash,
                });
            }
        };
        let dot = |at: P, r: f32, fill: u32, edge: u32| Ink::Dot {
            at: show(at),
            r,
            round: true,
            fill: rgb(fill).into(),
            edge: rgb(edge).into(),
            width: 1.4,
        };
        let mut layers = Vec::new();
        self.draw.film = self.red_film(sub);
        if let Some(film) = &self.draw.film {
            let o = self.stage_bounds.get().origin;
            layers.push(
                div()
                    .absolute()
                    .left(r.origin.x - o.x)
                    .top(r.origin.y - o.y)
                    .w(r.size.width)
                    .h(r.size.height)
                    .child(
                        img(film.clone())
                            .size_full()
                            .object_fit(gpui::ObjectFit::Fill),
                    )
                    .into_any_element(),
            );
        }
        if let Some(t) = &self.draw.trail {
            let quick = matches!(t["tool"].as_str(), Some("brush" | "pencil"));
            let color = t["color"]
                .as_str()
                .and_then(|c| theme::parse_hex(&c.to_lowercase()));
            let (color, strength) = if quick {
                (color.unwrap_or(0xffffff), num(t, "opacity", 100.) / 100.)
            } else {
                (0xffffff, 0.45)
            };
            let color = rgba(color << 8 | (strength * 255.).round() as u32);
            let width = (num(t, "size", 0.05) * s[0].min(s[1])) as f32;
            let p: Vec<P> = array(&t["p"])
                .iter()
                .map(|p| [at(p, 0) * s[0], at(p, 1) * s[1]])
                .collect();
            if let [one] = p[..] {
                ink.push(Ink::Dot {
                    at: show(one),
                    r: width / 2.,
                    round: true,
                    fill: color.into(),
                    edge: gpui::transparent_black(),
                    width: 0.,
                });
            } else {
                ink.push(Ink::Path {
                    p: p.into_iter().map(show).collect(),
                    closed: false,
                    width: width.max(1.),
                    color: color.into(),
                    dash: None,
                });
            }
        }
        let (handles, lines) = self.grips();
        for l in &lines {
            if l.shade {
                let p = l.p.iter().map(|p| show(*p)).collect();
                ink.push(Ink::Around(r, p, rgba(0x00000088).into()));
            }
            line(&mut ink, &l.p, l.closed, l.thin, None);
        }
        for g in &handles {
            let round = !matches!(g.look, Look::Square | Look::Knot);
            let pin = g.look == Look::Pin;
            let fill = match g.look {
                _ if g.on => 0x3d9bff,
                Look::Eye => 0xffd34d,
                _ => 0xffffff,
            };
            let p = self.shown_at(g);
            ink.push(Ink::Dot {
                at: show(p),
                r: if pin { 7. } else { 5. },
                round,
                fill: rgb(fill).into(),
                edge: rgb(0x1b2a3a).into(),
                width: 1.4,
            });
            if pin {
                ink.push(dot(p, 1.8, 0x1b2a3a, 0x1b2a3a));
            }
        }
        for (k, on) in self.draw.snap.into_iter().enumerate() {
            if on {
                let mid = [s[0] / 2., s[1] / 2.];
                let p = if k == 0 {
                    [[mid[0], 0.], [mid[0], s[1]]]
                } else {
                    [[0., mid[1]], [s[0], mid[1]]]
                };
                ink.push(Ink::Path {
                    p: p.map(show).to_vec(),
                    closed: false,
                    width: 1.,
                    color: rgb(0xff4fa3).into(),
                    dash: None,
                });
            }
        }
        let work = sub.map(|s| s.work);
        let dash = Some([5., 4.]);
        if self.draw.area.len() > 1 && matches!(work, Some(Work::Paint | Work::Perspective)) {
            line(&mut ink, &self.draw.area, true, false, dash);
            if let Some(by) = self.draw.area_by {
                let moved: Vec<P> = self
                    .draw
                    .area
                    .iter()
                    .map(|p| [p[0] + by[0], p[1] + by[1]])
                    .collect();
                line(&mut ink, &moved, true, false, dash);
            }
        }
        if let Some(l) = self.draw.line {
            line(&mut ink, &l, false, false, None);
            for p in l {
                ink.push(dot(p, 4., 0xffffff, 0x1b2a3a));
            }
        }
        let hover = self
            .pointer
            .filter(|p| r.contains(p))
            .map(|p| self.on_stage(p));
        if let (Some(Work::Pen), Some(h), Some(sub)) = (work, hover, sub) {
            let last = array(&self.spot(sub.at)["paths"])
                .last()
                .filter(|p| p["closed"] != true)
                .and_then(|p| array(&p["points"]).last().map(knot));
            if let (Some(k), Some(b)) = (last, self.frame_of(sub)) {
                let from = b.knot(s, &k, 0);
                line(&mut ink, &[from, h], false, true, Some([3., 4.]));
            }
        }
        if work == Some(Work::Paint) && self.draw.tool().way == "source" {
            // While painting, the cross shows what is being copied right now.
            let at = match (self.draw.src_offset, hover, self.draw.source) {
                (Some(by), Some(h), _) => Some([h[0] + by[0] * s[0], h[1] + by[1] * s[1]]),
                (_, _, Some(p)) => Some([p[0] * s[0], p[1] * s[1]]),
                _ => None,
            };
            if let Some([x, y]) = at {
                line(&mut ink, &[[x - 9., y], [x + 9., y]], false, false, None);
                line(&mut ink, &[[x, y - 9.], [x, y + 9.]], false, false, None);
            }
        }
        let width = self.brush_width();
        if let Some(h) = hover.filter(|_| width > 0.) {
            let r = (width / 2.).max(1.5) as f32;
            for (r, color, width) in [(r + 0.8, 0x00000088, 2.6), (r, 0xffffffff, 1.2)] {
                ink.push(Ink::Dot {
                    at: show(h),
                    r,
                    round: true,
                    fill: gpui::transparent_black(),
                    edge: rgba(color).into(),
                    width,
                });
            }
        }
        let mut labels = Vec::new();
        if notes {
            self.notes_ink(&mut ink, &line, &dot, &mut labels);
        }
        layers.push(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    for i in ink {
                        i.paint(window);
                    }
                },
            )
            .absolute()
            .inset_0()
            .into_any_element(),
        );
        layers.extend(labels);
        layers
    }

    #[allow(clippy::type_complexity)]
    fn notes_ink(
        &self,
        ink: &mut Vec<Ink>,
        line: &dyn Fn(&mut Vec<Ink>, &[P], bool, bool, Option<[f32; 2]>),
        dot: &dyn Fn(P, f32, u32, u32) -> Ink,
        labels: &mut Vec<AnyElement>,
    ) {
        let s = self.stage_size();
        let o = {
            let (r, b) = (self.picture_rect().origin, self.stage_bounds.get().origin);
            point(r.x - b.x, r.y - b.y)
        };
        let label = |p: P, words: String| {
            let p = [p[0], p[1].clamp(12., (s[1] - 12.).max(12.))];
            // Near the right edge it stands on the other side of the point.
            let left = p[0] > s[0] * 0.8;
            let shift = if left { -24. } else { 0. };
            div()
                .absolute()
                .top(o.y + px(p[1] as f32 - 10.))
                .when(!left, |d| d.left(o.x + px(p[0] as f32)))
                .when(left, |d| {
                    let b = self.stage_bounds.get().size.width;
                    d.right(b - o.x - px((p[0] + shift) as f32))
                })
                .h(px(20.))
                .px(px(6.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .bg(rgba((PANEL() << 8) | 0xe0))
                .border_1()
                .border_color(rgb(LINE()))
                .text_size(px(12.))
                .text_color(rgb(TEXT()))
                .whitespace_nowrap()
                .child(words)
                .into_any_element()
        };
        let list = self
            .photo
            .as_ref()
            .map_or(&[][..], |p| array(&p.edits["notes"]));
        let mut count = 0;
        for n in list.iter().chain(&self.draw.measure) {
            let p = [num(n, "x", 0.) * s[0], num(n, "y", 0.) * s[1]];
            match n["kind"].as_str().unwrap_or_default() {
                "ruler" => {
                    let q = [num(n, "x2", 0.) * s[0], num(n, "y2", 0.) * s[1]];
                    line(ink, &[p, q], false, false, None);
                    for p in [p, q] {
                        ink.push(dot(p, 4., 0x1678df, 0xffffff));
                    }
                    let (length, angle) = self.measured(n);
                    let mid = [(p[0] + q[0]) / 2. + 12., (p[1] + q[1]) / 2.];
                    labels.push(label(mid, format!("{length} px　{angle:.1}°")));
                }
                "count" => {
                    count += 1;
                    ink.push(dot(p, 10., 0x1678df, 0xffffff));
                    labels.push(
                        div()
                            .absolute()
                            .left(o.x + px(p[0] as f32 - 15.))
                            .top(o.y + px(p[1] as f32 - 10.))
                            .w(px(30.))
                            .h(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(0xffffff))
                            .child(count.to_string())
                            .into_any_element(),
                    );
                }
                "sample" => {
                    let c = self.color_at(n);
                    ink.push(dot(p, 7., c.unwrap_or(DIM()), 0xffffff));
                    if let Some(c) = c {
                        labels.push(label([p[0] + 12., p[1]], theme::hex(c)));
                    }
                }
                _ => {
                    ink.push(dot(p, 6., 0xe3a008, 0xffffff));
                    let words = n["text"].as_str().unwrap_or_default();
                    if !words.is_empty() {
                        let mut short: String = words.chars().take(40).collect();
                        if words.chars().count() > 40 {
                            short.push('…');
                        }
                        labels.push(label([p[0] + 12., p[1]], short));
                    }
                }
            }
        }
    }

    /// What is kept from scaling, or held still while pushing, in red.
    fn red_film(&self, sub: Option<Subject>) -> Option<Arc<RenderImage>> {
        let p = self.photo.as_ref()?;
        let list: Vec<(&V, bool)> = if self.tool == Tool::Crop {
            if self.draw.crop_view != "keep" {
                return None;
            }
            array(&p.edits["contentScale"]["keep"])
                .iter()
                .map(|s| (s, s["erase"] == true))
                .collect()
        } else {
            if sub?.work != Work::Liquify
                || !matches!(self.draw.push(), "freeze" | "thaw")
                || self.draw.grip == "face"
            {
                return None;
            }
            array(&self.spot("reshape")["strokes"])
                .iter()
                .filter(|s| s["tool"] == "freeze" || s["tool"] == "thaw")
                .map(|s| (s, s["tool"] == "thaw"))
                .collect()
        };
        if list.is_empty() {
            return None;
        }
        let s = self.stage_size();
        let k = 480. / s[0].max(s[1]);
        film(
            &list,
            (s[0] * k).round().max(1.) as usize,
            (s[1] * k).round().max(1.) as usize,
        )
    }

    // ----- places that depend on more than one layer --------------------------------

    /// How far a layer reaches across and down, in parts of the canvas.
    fn reach(&self, l: &V) -> Option<[P; 2]> {
        let s = self.stage_size();
        let h = (1600. * s[1] / s[0]).round().max(1.) as usize;
        let b = self.s.layer_box(l, 1600, h)?;
        let (sin, cos) = b[4].to_radians().sin_cos();
        let (w, t) = (b[2] * s[0], b[3] * s[1]);
        let half = [
            ((w * cos).abs() + (t * sin).abs()) / 2. / s[0],
            ((w * sin).abs() + (t * cos).abs()) / 2. / s[1],
        ];
        Some(std::array::from_fn(|k| [b[k] - half[k], b[k] + half[k]]))
    }

    pub(super) fn align_layer(
        &mut self,
        to: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let l = self.current_layer().clone();
        let Some([x, y]) = self.reach(&l) else { return };
        let mid = |v: P| 0.5 - (v[0] + v[1]) / 2.;
        let by = match to {
            "left" => [-x[0], 0.],
            "center" => [mid(x), 0.],
            "right" => [1. - x[1], 0.],
            "top" => [0., -y[0]],
            "middle" => [0., mid(y)],
            _ => [0., 1. - y[1]],
        };
        let i = self.layer_sel;
        self.patch("位置をそろえる", window, cx, |e| {
            shift_layer(&mut e["layers"][i], by);
        });
        cx.notify();
    }

    /// Puts the same distance between the layers beside the selected one.
    pub(super) fn spread_layers(
        &mut self,
        down: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let layers = self.layers();
        let k = usize::from(down);
        let mut all: Vec<(usize, P)> = super::layers::siblings(&layers, self.layer_sel)
            .into_iter()
            .filter(|i| {
                matches!(
                    layers[*i]["kind"].as_str(),
                    Some("text" | "shape" | "image")
                )
            })
            .filter_map(|i| Some((i, self.reach(&layers[i])?[k])))
            .collect();
        if all.len() < 3 {
            return;
        }
        all.sort_by(|a, b| (a.1[0] + a.1[1]).total_cmp(&(b.1[0] + b.1[1])));
        let (first, last) = (all[0].1, all[all.len() - 1].1);
        let sizes: f64 = all.iter().map(|(_, v)| v[1] - v[0]).sum();
        let gap = (last[1] - first[0] - sizes) / (all.len() - 1) as f64;
        self.patch("等間隔に並べる", window, cx, |e| {
            let mut at = first[0];
            for (i, v) in all {
                let mut by = [0.; 2];
                by[k] = at - v[0];
                shift_layer(&mut e["layers"][i], by);
                at += v[1] - v[0] + gap;
            }
        });
        cx.notify();
    }
}

fn shift_layer(l: &mut V, by: P) {
    let Some(kind) = l["kind"].as_str().map(str::to_owned) else {
        return;
    };
    let def = if kind == "image" { 0. } else { 0.5 };
    let v = &mut l[&kind];
    for (k, by) in ["x", "y"].into_iter().zip(by) {
        if by != 0. {
            v[k] = json!(r4(num(v, k, def) + by));
        }
    }
}

/// From a face's own circle to the photo.
fn face_out(f: &V, s: P, p: P) -> P {
    let q = turn(
        [
            p[0] * num(f, "w", 0.24) * s[0] / 2.,
            p[1] * num(f, "h", 0.3) * s[1] / 2.,
        ],
        num(f, "angle", 0.),
    );
    [
        num(f, "x", 0.5) * s[0] + q[0],
        num(f, "y", 0.45) * s[1] + q[1],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: P = [800., 600.];
    fn near(a: P, b: P) {
        assert!(apart(a, b) < 0.2, "{a:?} is not {b:?}");
    }

    #[test]
    fn a_box_and_its_inside_agree() {
        let b = frame(
            &json!({"x": 0.3, "y": 0.6, "w": 0.5, "h": 0.2, "angle": 33, "flip": true}),
            1.,
            1.,
        );
        for p in [[0., 0.], [1., 0.3], [0.2, 0.9]] {
            let q = b.out(S, p[0], p[1]);
            let r = b.unit(S, q);
            assert!(apart(p, r) < 1e-9);
        }
        assert_eq!(b.mirrored([0.2, 0.3]), [0.8, 0.3]);
    }

    #[test]
    fn dragging_a_corner_leaves_the_opposite_one() {
        let v = json!({"x": 0.4, "y": 0.5, "w": 0.4, "h": 0.3, "angle": 20});
        let b = frame(&v, 1., 1.);
        let still = b.out(S, 0., 0.);
        let n = resized(&b, S, (1, 1), [700., 550.], false, false);
        near(n.out(S, 0., 0.), still);
        near(n.out(S, 1., 1.), [700., 550.]);
        // From the middle, the middle stays.
        let n = resized(&b, S, (1, 0), [700., 550.], true, false);
        near(n.out(S, 0.5, 0.5), b.out(S, 0.5, 0.5));
        // Written back, a shape has the same box.
        let mut to = v.clone();
        put_frame(Work::Shape, &mut to, &v, &b, &n, S);
        near(frame(&to, 1., 1.).out(S, 1., 0.), n.out(S, 1., 0.));
    }

    #[test]
    fn text_grows_with_its_box() {
        let v = json!({"text": "文字", "size": 10, "x": 0.2, "y": 0.3, "align": "start"});
        let b = lumen_engine::layer_box(&json!({"kind": "text", "text": v}), 1600, 1200);
        // Without any typeface on this computer there is nothing to measure.
        let Some(b) = b else { return };
        let b = Frame {
            mid: [b[0], b[1]],
            size: [b[2], b[3]],
            ..frame(&v, 1., 1.)
        };
        let still = b.out(S, 0., 0.);
        let n = resized(&b, S, (1, 1), b.out(S, 2., 2.), false, true);
        let mut to = v.clone();
        put_frame(Work::Text, &mut to, &v, &b, &n, S);
        assert!((num(&to, "size", 0.) - 20.).abs() < 0.1, "{to}");
        let c = lumen_engine::layer_box(&json!({"kind": "text", "text": to}), 1600, 1200).unwrap();
        let c = Frame {
            mid: [c[0], c[1]],
            size: [c[2], c[3]],
            ..frame(&to, 1., 1.)
        };
        assert!(apart(c.out(S, 0., 0.), still) < 3.);
    }

    #[test]
    fn a_split_curve_keeps_its_form() {
        let a = [0., 0., 0., 0., 0.3, 0.5];
        let c = [1., 0., -0.2, 0.6, 0., 0.];
        let (mut l, mut r) = (a, c);
        let m = split(&mut l, &mut r, 0.4);
        for t in [0.1, 0.4, 0.8] {
            near(on_curve(&l, &m, t), on_curve(&a, &c, 0.4 * t));
            near(on_curve(&m, &r, t), on_curve(&a, &c, 0.4 + 0.6 * t));
        }
    }

    #[test]
    fn the_box_of_a_pen_shape_fits_without_moving_it() {
        let mut v = json!({"type": "path", "x": 0.5, "y": 0.5, "w": 1, "h": 1, "paths": [
            {"closed": true, "points": [[0.2, 0.3], [0.7, 0.3, -0.1, 0, 0.1, 0.05], [0.5, 0.8]]}]});
        let points = |v: &V| -> Vec<P> {
            let b = frame(v, 0.4, 0.3);
            array(&v["paths"][0]["points"])
                .iter()
                .flat_map(|p| [0, 1, 2].map(|e| b.knot(S, &knot(p), e)))
                .collect()
        };
        let old = points(&v);
        let b = frame(&v, 0.4, 0.3);
        assert!(fit_path(&mut v, &b, S));
        assert!(num(&v, "w", 1.) < 0.7);
        for (a, b) in old.into_iter().zip(points(&v)) {
            near(a, b);
        }
        let b = frame(&v, 0.4, 0.3);
        assert!(!fit_path(&mut v, &b, S), "fits already");
    }

    #[test]
    fn a_new_pin_stands_where_it_was_set() {
        let home = json!({"pins": [[0.2, 0.2, 0.1, 0], [0.8, 0.2, 0.1, 0.1]]});
        let p = new_pin(&home, S, [0.5, 0.6]);
        assert!((at(&p, 0) + at(&p, 2) - 0.5).abs() < 1e-3);
        assert!((at(&p, 1) + at(&p, 3) - 0.6).abs() < 1e-3);
        // It knows that the others have already moved the picture here.
        assert!(at(&p, 2).abs() > 0.05);
        let first = new_pin(&json!({}), S, [0.5, 0.6]);
        assert_eq!(first, json!([0.5, 0.6, 0.0, 0.0]));
    }

    #[test]
    fn a_plane_turns_to_the_front() {
        let q = straight_quad(&json!([[0.2, 0.1], [0.8, 0.3], [0.8, 0.7], [0.2, 0.9]]));
        assert_eq!(q[0][1], q[1][1]);
        assert_eq!(q[1][0], q[2][0]);
        let map = square_to(std::array::from_fn(|i| pair(&q[i]))).unwrap();
        assert!(apart(map(0.5, 0.5), [0.5, 0.5]) < 1e-3);
    }

    #[test]
    fn small_helpers() {
        assert_eq!(thousands(1234567), "1,234,567");
        assert_eq!(thousands(12), "12");
        assert_eq!(upright(190.), -170.);
        let square = [[0., 0.], [10., 0.], [10., 10.], [0., 10.]];
        assert!(inside(&square, [5., 5.]) && !inside(&square, [15., 5.]));
        let s = json!({"size": 0.5, "p": [[0.5, 0.5]]});
        assert!(film(&[(&s, false)], 20, 10).is_some());
    }

    #[test]
    fn brushes_make_strokes_the_engine_takes() {
        for t in &DRAW.tools {
            assert!(
                ["stroke", "line", "area", "patch", "point", "source"].contains(&t.way),
                "{}",
                t.id
            );
        }
        let l = json!({"kind": "image", "image": {"asset": lumen_engine::OWN_PHOTO}});
        assert!(crate::gui::draw::own_photo(&l));
        assert_eq!(
            crate::gui::draw::pin_home(&l).as_deref(),
            Some("image.warp")
        );
    }
}
