//! Where a layer's own box lands on the picture: its position, turn, and the
//! bends of text, shapes and placed photos.
use crate::{
    fx::tools::Px,
    settings::{flag, number},
};
use rayon::prelude::*;
use serde_json::Value;

/// The bends that `style` can name.
pub const STYLES: [&str; 16] = [
    "none",
    "arc",
    "arc-lower",
    "arc-upper",
    "arch",
    "bulge",
    "shell-lower",
    "shell-upper",
    "flag",
    "wave",
    "fish",
    "rise",
    "fisheye",
    "inflate",
    "squeeze",
    "twist",
];

/// A bend of the unit square: a named style, a net of 4 × 4 points, pins that
/// pull it, and four free corners, one after another.
#[derive(Clone)]
pub(crate) struct Warp {
    style: usize,
    upright: bool,
    bend: f32,
    side: f32,
    tall: f32,
    net: Option<[[f32; 2]; 16]>,
    corners: Option<[f32; 8]>,
    pins: Vec<Pin>,
    loose: bool,
}

/// A point that is held and where it goes.
type Pin = ([f32; 2], [f32; 2]);

/// Read pins `[x, y, dx, dy, angle]`, given in parts of a box of `w` × `h`.
/// A turned pin brings two more that turn its surroundings with it.
pub(crate) fn pins(v: &Value, (w, h): (f32, f32)) -> Vec<Pin> {
    let mut out = Vec::new();
    for p in v.as_array().into_iter().flatten().take(60) {
        let n = |i: usize| p[i].as_f64().unwrap_or(0.) as f32;
        let from = [n(0) * w, n(1) * h];
        let to = [from[0] + n(2) * w, from[1] + n(3) * h];
        out.push((from, to));
        if n(4) != 0. {
            let r = w.min(h) * 0.04;
            let (sn, cs) = n(4).to_radians().sin_cos();
            for (x, y) in [(r, 0.), (-r, 0.), (0., r), (0., -r)] {
                out.push((
                    [from[0] + x, from[1] + y],
                    [to[0] + x * cs - y * sn, to[1] + x * sn + y * cs],
                ));
            }
        }
    }
    out
}
/// Move a point with the pins around it, turning rather than stretching what
/// lies between them. `loose` also lets it grow and shrink.
pub(crate) fn pinned(pins: &[Pin], loose: bool, x: f32, y: f32) -> (f32, f32) {
    let weight = |p: &[f32; 2]| {
        let d = (p[0] - x).powi(2) + (p[1] - y).powi(2);
        1. / (d + 1e-3)
    };
    let (mut sum, mut a, mut b) = (0., [0f32; 2], [0f32; 2]);
    for (p, q) in pins {
        let w = weight(p);
        sum += w;
        for k in 0..2 {
            a[k] += p[k] * w;
            b[k] += q[k] * w;
        }
    }
    if sum <= 0. {
        return (x, y);
    }
    let (a, b) = (a.map(|v| v / sum), b.map(|v| v / sum));
    let (mut dot, mut cross, mut size) = (0f32, 0f32, 0f32);
    for (p, q) in pins {
        let w = weight(p) / sum;
        let (u, v) = ([p[0] - a[0], p[1] - a[1]], [q[0] - b[0], q[1] - b[1]]);
        dot += w * (u[0] * v[0] + u[1] * v[1]);
        cross += w * (u[0] * v[1] - u[1] * v[0]);
        size += w * (u[0] * u[0] + u[1] * u[1]);
    }
    let len = dot.hypot(cross);
    let (mut cs, mut sn) = if len > 1e-9 {
        (dot / len, cross / len)
    } else {
        (1., 0.)
    };
    if loose && size > 1e-9 {
        let k = (len / size).clamp(0.05, 20.);
        (cs, sn) = (cs * k, sn * k);
    }
    let (dx, dy) = (x - a[0], y - a[1]);
    (b[0] + dx * cs - dy * sn, b[1] + dx * sn + dy * cs)
}
pub(crate) fn valid_pins(v: &Value) -> bool {
    v.as_array().is_some_and(|l| {
        l.len() <= 60
            && l.iter().all(|p| {
                p.as_array().is_some_and(|p| {
                    matches!(p.len(), 4 | 5)
                        && p.iter().enumerate().all(|(i, n)| {
                            let max = if i == 4 { 360. } else { 4. };
                            n.as_f64().is_some_and(|n| n.abs() <= max)
                        })
                })
            })
    })
}

/// The projective map that takes the unit square to four points (clockwise
/// from the top left), as the eight free numbers of its matrix.
pub(crate) fn square_to(q: [[f32; 2]; 4]) -> Option<[f32; 8]> {
    let [a, b, c, d] = q.map(|p| p.map(f64::from));
    let (dx1, dy1) = (b[0] - c[0], b[1] - c[1]);
    let (dx2, dy2) = (d[0] - c[0], d[1] - c[1]);
    let (sx, sy) = (a[0] - b[0] + c[0] - d[0], a[1] - b[1] + c[1] - d[1]);
    let det = dx1 * dy2 - dx2 * dy1;
    if det.abs() < 1e-9 {
        return None;
    }
    let g = (sx * dy2 - dx2 * sy) / det;
    let h = (dx1 * sy - sx * dy1) / det;
    let m = [
        b[0] - a[0] + g * b[0],
        d[0] - a[0] + h * d[0],
        a[0],
        b[1] - a[1] + g * b[1],
        d[1] - a[1] + h * d[1],
        a[1],
        g,
        h,
    ];
    m.iter().all(|v| v.is_finite()).then(|| m.map(|v| v as f32))
}
pub(crate) fn project(m: &[f32; 8], u: f32, v: f32) -> (f32, f32) {
    let w = m[6] * u + m[7] * v + 1.;
    // Beyond the horizon a point has no place; keep it far away but finite.
    let w = if w.abs() < 1e-4 { 1e-4 } else { w };
    (
        (m[0] * u + m[1] * v + m[2]) / w,
        (m[3] * u + m[4] * v + m[5]) / w,
    )
}
/// The inverse of a projective map.
pub(crate) fn invert(m: &[f32; 8]) -> Option<[f32; 8]> {
    let m = m.map(f64::from);
    let [a, b, c, d, e, f, g, h] = m;
    let i = 1.;
    let k = [
        e * i - f * h,
        c * h - b * i,
        b * f - c * e,
        f * g - d * i,
        a * i - c * g,
        c * d - a * f,
        d * h - e * g,
        b * g - a * h,
        a * e - b * d,
    ];
    (k[8].abs() > 1e-12).then(|| [0, 1, 2, 3, 4, 5, 6, 7].map(|j| (k[j] / k[8]) as f32))
}

fn pairs<const N: usize>(v: &Value) -> Option<[[f32; 2]; N]> {
    let list = v.as_array().filter(|l| l.len() == N)?;
    let mut out = [[0.; 2]; N];
    for (o, p) in out.iter_mut().zip(list) {
        for (k, o) in o.iter_mut().enumerate() {
            *o = p[k].as_f64()?.clamp(-4., 4.) as f32;
        }
    }
    Some(out)
}

impl Warp {
    pub fn new(v: &Value) -> Option<Self> {
        let n = |k| number(v, k, -100., 100., 0.) as f32 / 100.;
        let style = v["style"]
            .as_str()
            .and_then(|s| STYLES.iter().position(|x| *x == s))
            .unwrap_or(0);
        let net = pairs::<16>(&v["net"]).filter(|n| n.iter().flatten().any(|v| *v != 0.));
        let corners = pairs::<4>(&v["corners"])
            .filter(|c| c.iter().flatten().any(|v| *v != 0.))
            .and_then(|c| {
                square_to([
                    c[0],
                    [1. + c[1][0], c[1][1]],
                    [1. + c[2][0], 1. + c[2][1]],
                    [c[3][0], 1. + c[3][1]],
                ])
            });
        let out = Self {
            style,
            upright: flag(v, "vertical"),
            bend: n("bend"),
            side: n("side"),
            tall: n("tall"),
            net,
            corners,
            pins: pins(&v["pins"], (1., 1.)),
            loose: v["mode"] == "similar",
        };
        let still = (out.style == 0 || out.bend == 0.) && out.side == 0. && out.tall == 0.;
        (!still || out.net.is_some() || out.corners.is_some() || out.pins.iter().any(|p| p.0 != p.1))
            .then_some(out)
    }

    /// Where the point (u, v) of a box of `w` × `h` pixels goes, both in
    /// parts of the box.
    pub fn at(&self, u: f32, v: f32, w: f32, h: f32) -> (f32, f32) {
        let (mut u, mut v) = (u, v);
        if self.style > 0 && self.bend != 0. {
            if self.upright {
                (v, u) = self.styled(v, u, h, w);
            } else {
                (u, v) = self.styled(u, v, w, h);
            }
        }
        if self.side != 0. || self.tall != 0. {
            let (s, t) = (2. * u - 1., 2. * v - 1.);
            u = (s * (1. + self.tall * t * 0.7) + 1.) / 2.;
            v = (t * (1. + self.side * s * 0.7) + 1.) / 2.;
        }
        if let Some(net) = &self.net {
            let bern = |t: f32| {
                let r = 1. - t;
                [r * r * r, 3. * t * r * r, 3. * t * t * r, t * t * t]
            };
            let (bu, bv) = (bern(u), bern(v));
            let (mut du, mut dv) = (0., 0.);
            for (j, y) in bv.iter().enumerate() {
                for (i, x) in bu.iter().enumerate() {
                    du += net[4 * j + i][0] * x * y;
                    dv += net[4 * j + i][1] * x * y;
                }
            }
            u += du;
            v += dv;
        }
        if !self.pins.is_empty() {
            // Distances count as they are seen, not as parts of the box.
            let seen = |p: [f32; 2]| [p[0] * w, p[1] * h];
            let list: Vec<Pin> = self.pins.iter().map(|p| (seen(p.0), seen(p.1))).collect();
            let (x, y) = pinned(&list, self.loose, u * w, v * h);
            (u, v) = (x / w, y / h);
        }
        match &self.corners {
            Some(m) => project(m, u, v),
            None => (u, v),
        }
    }

    fn styled(&self, u: f32, v: f32, w: f32, h: f32) -> (f32, f32) {
        use std::f32::consts::PI;
        let b = self.bend;
        let (s, t) = (2. * u - 1., 2. * v - 1.);
        let hump = 1. - s * s;
        let back = |s: f32, t: f32| ((s + 1.) / 2., (t + 1.) / 2.);
        match STYLES[self.style] {
            "arc" => {
                // The middle line becomes part of a circle of the same length.
                let half = b * PI / 2.;
                let r = w / 2. / half;
                let y = t * h / 2.;
                let ring = r - y;
                let (sn, cs) = (s * half).sin_cos();
                ((ring * sn) / w + 0.5, (r - ring * cs) / h + 0.5)
            }
            "arc-lower" => back(s, t + b * hump * v * 1.2),
            "arc-upper" => back(s, t - b * hump * (1. - v) * 1.2),
            "arch" => back(s, t - b * hump),
            "bulge" => back(s, t * (1. + b * hump * 0.9)),
            "shell-lower" => back(s * (1. + b * v * 0.5), t + b * hump * v * 0.9),
            "shell-upper" => back(
                s * (1. + b * (1. - v) * 0.5),
                t - b * hump * (1. - v) * 0.9,
            ),
            "flag" => back(s, t + b * 0.7 * (PI * s).sin()),
            "wave" => back(s, t + b * 0.7 * (PI * s).sin() * (1. - t * t)),
            "fish" => back(
                s,
                t * (1. + b * 0.8 * ((s + 0.3) * PI * 0.75).cos() - b.abs() * 0.1),
            ),
            "rise" => back(s, t - b * (u * u * (3. - 2. * u) * 2. - 1.)),
            "fisheye" => {
                let r = s.hypot(t).min(1.);
                let k = 1. + b * 0.6 * (1. - r * r);
                back(s * k, t * k)
            }
            "inflate" => back(
                s * (1. + b * 0.35 * (1. - t * t)),
                t * (1. + b * 0.6 * hump),
            ),
            "squeeze" => back(
                s * (1. - b * 0.45 * (1. - t * t)),
                t * (1. + b * 0.3 * hump),
            ),
            _ => {
                let r = s.hypot(t).min(1.);
                let (sn, cs) = (b * PI * (1. - r) * (1. - r)).sin_cos();
                let (x, y) = (s * w, t * h);
                back((x * cs - y * sn) / w, (x * sn + y * cs) / h)
            }
        }
    }
}

/// A box on the canvas, in pixels.
#[derive(Clone)]
pub(crate) struct Place {
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
    /// Sine and cosine of the turn, clockwise on the screen.
    pub turn: (f32, f32),
    pub flip: (bool, bool),
    pub warp: Option<Warp>,
}
impl Place {
    /// The box that `x`, `y`, `w`, `h` and `angle` describe in parts of the
    /// canvas.
    pub fn new(v: &Value, w: usize, h: usize) -> Self {
        let n = |k, lo, hi, def| number(v, k, lo, hi, def) as f32;
        Self {
            cx: n("x", -3., 4., 0.5) * w as f32,
            cy: n("y", -3., 4., 0.5) * h as f32,
            w: (n("w", 0., 8., 0.4) * w as f32).max(0.01),
            h: (n("h", 0., 8., 0.3) * h as f32).max(0.01),
            turn: n("angle", -180., 180., 0.).to_radians().sin_cos(),
            flip: (flag(v, "flip"), flag(v, "flipY")),
            warp: Warp::new(&v["warp"]),
        }
    }
    /// The canvas position of a point given from the middle of the box.
    pub fn point(&self, x: f32, y: f32) -> (f32, f32) {
        let (mut x, mut y) = (x, y);
        if self.flip.0 {
            x = -x;
        }
        if self.flip.1 {
            y = -y;
        }
        if let Some(warp) = &self.warp {
            let (u, v) = warp.at(x / self.w + 0.5, y / self.h + 0.5, self.w, self.h);
            x = (u - 0.5) * self.w;
            y = (v - 0.5) * self.h;
        }
        let (sn, cs) = self.turn;
        (self.cx + x * cs - y * sn, self.cy + x * sn + y * cs)
    }
}

/// Draw a picture given on the unit square through a net of small triangles.
/// `to` places a point of the square on the canvas, `from` reads the colour
/// there. Returns the pixels and how much of each is covered.
pub(crate) fn drape(
    w: usize,
    h: usize,
    size: (f32, f32),
    to: impl Fn(f32, f32) -> (f32, f32) + Sync,
    from: impl Fn(f32, f32) -> Px + Sync,
) -> (Vec<Px>, Vec<f32>) {
    const N: usize = 56;
    // A little beyond the edge, so that the edge itself can be smooth.
    let edge = (1.5 / size.0.max(1.), 1.5 / size.1.max(1.));
    let axis = |i: usize, e: f32| {
        let t = i as f32 / N as f32;
        (t * (1. + 2. * e)) - e
    };
    let net: Vec<([f32; 2], [f32; 2])> = (0..(N + 1) * (N + 1))
        .into_par_iter()
        .map(|i| {
            let (u, v) = (axis(i % (N + 1), edge.0), axis(i / (N + 1), edge.1));
            let (x, y) = to(u, v);
            ([x, y], [u, v])
        })
        .collect();
    type Corner = ([f32; 2], [f32; 2]);
    let mut triangles: Vec<[Corner; 3]> = Vec::with_capacity(N * N * 2);
    for y in 0..N {
        for x in 0..N {
            let i = y * (N + 1) + x;
            let (a, b, c, d) = (net[i], net[i + 1], net[i + N + 2], net[i + N + 1]);
            for t in [[a, b, c], [a, c, d]] {
                if t.iter().all(|p| p.0.iter().all(|v| v.abs() < 1e6)) {
                    triangles.push(t);
                }
            }
        }
    }
    let mut px = vec![[0.; 3]; w * h];
    let mut cover = vec![0.; w * h];
    const ROWS: usize = 32;
    px.par_chunks_mut(w * ROWS)
        .zip(cover.par_chunks_mut(w * ROWS))
        .enumerate()
        .for_each(|(strip, (px, cover))| {
            let top = (strip * ROWS) as f32;
            let rows = px.len() / w;
            for t in &triangles {
                let [p0, p1, p2] = t.map(|c| c.0);
                let lo = p0[1].min(p1[1]).min(p2[1]);
                let hi = p0[1].max(p1[1]).max(p2[1]);
                if hi < top || lo > top + rows as f32 {
                    continue;
                }
                let area = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p2[0] - p0[0]) * (p1[1] - p0[1]);
                if area.abs() < 1e-9 {
                    continue;
                }
                let left = p0[0].min(p1[0]).min(p2[0]);
                let right = p0[0].max(p1[0]).max(p2[0]);
                let y0 = (lo - top - 0.5).ceil().max(0.) as usize;
                let y1 = ((hi - top - 0.5).floor() + 1.).clamp(0., rows as f32) as usize;
                let x0 = (left - 0.5).ceil().max(0.) as usize;
                let x1 = ((right - 0.5).floor() + 1.).clamp(0., w as f32) as usize;
                for y in y0..y1 {
                    let qy = y as f32 + top + 0.5;
                    for x in x0..x1 {
                        let qx = x as f32 + 0.5;
                        let a = ((p1[0] - qx) * (p2[1] - qy) - (p2[0] - qx) * (p1[1] - qy)) / area;
                        let b = ((p2[0] - qx) * (p0[1] - qy) - (p0[0] - qx) * (p2[1] - qy)) / area;
                        let c = 1. - a - b;
                        if a < -1e-4 || b < -1e-4 || c < -1e-4 {
                            continue;
                        }
                        let uv = |k: usize| a * t[0].1[k] + b * t[1].1[k] + c * t[2].1[k];
                        let (u, v) = (uv(0), uv(1));
                        let far =
                            (u.min(1. - u) * size.0).min(v.min(1. - v) * size.1);
                        let k = (far + 0.5).clamp(0., 1.);
                        if k > 0. {
                            let i = y * w + x;
                            px[i] = from(u.clamp(0., 1.), v.clamp(0., 1.));
                            cover[i] = k;
                        }
                    }
                }
            }
        });
    (px, cover)
}

pub(crate) fn valid(v: &Value) -> bool {
    let points = |x: &Value, n: usize| {
        x.as_array().is_some_and(|l| {
            l.len() == n
                && l.iter().all(|p| {
                    p.as_array().is_some_and(|p| {
                        p.len() == 2
                            && p.iter()
                                .all(|n| n.as_f64().is_some_and(|n| n.abs() <= 4.))
                    })
                })
        })
    };
    v.as_object().is_some_and(|o| {
        o.iter().all(|(k, x)| match k.as_str() {
            "style" => x.as_str().is_some_and(|s| STYLES.contains(&s)),
            "vertical" => x.is_boolean(),
            "bend" | "side" | "tall" => x.as_f64().is_some_and(|n| n.abs() <= 100.),
            "net" => points(x, 16),
            "corners" => points(x, 4),
            "pins" => valid_pins(x),
            "mode" => matches!(x.as_str(), Some("rigid" | "similar")),
            _ => false,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn corners_go_where_they_are_put() {
        let w = Warp::new(&json!({"corners": [[0.1, 0.2], [0.0, 0.0], [-0.2, 0.1], [0.0, -0.3]]}))
            .unwrap();
        for (p, q) in [
            ((0., 0.), (0.1, 0.2)),
            ((1., 0.), (1., 0.)),
            ((1., 1.), (0.8, 1.1)),
            ((0., 1.), (0., 0.7)),
        ] {
            let r = w.at(p.0, p.1, 100., 80.);
            assert!((r.0 - q.0).abs() < 1e-4 && (r.1 - q.1).abs() < 1e-4, "{r:?}");
        }
        assert!(Warp::new(&json!({"style": "arc", "bend": 0})).is_none());
    }

    #[test]
    fn a_projection_can_be_undone() {
        let m = square_to([[0.1, 0.0], [0.9, 0.1], [1.2, 1.], [0., 0.8]]).unwrap();
        let back = invert(&m).unwrap();
        let (x, y) = project(&m, 0.3, 0.6);
        let (u, v) = project(&back, x, y);
        assert!((u - 0.3).abs() < 1e-3 && (v - 0.6).abs() < 1e-3);
    }

    #[test]
    fn every_bend_keeps_the_picture_finite() {
        for style in STYLES {
            for bend in [-100, -40, 60, 100] {
                let Some(w) = Warp::new(&json!({"style": style, "bend": bend, "side": 30})) else {
                    continue;
                };
                for i in 0..=20 {
                    let (u, v) = w.at(i as f32 / 20., 0.4, 300., 90.);
                    assert!(u.is_finite() && v.is_finite() && u.abs() < 9. && v.abs() < 9.);
                }
            }
        }
    }

    #[test]
    fn a_draped_picture_fills_its_box() {
        let place = Place::new(&json!({"x": 0.5, "y": 0.5, "w": 0.5, "h": 0.5}), 80, 60);
        let (px, cover) = drape(
            80,
            60,
            (place.w, place.h),
            |u, v| place.point((u - 0.5) * place.w, (v - 0.5) * place.h),
            |u, v| [u, v, 0.],
        );
        let area: f32 = cover.iter().sum();
        assert!((area - 40. * 30.).abs() < 30., "{area}");
        let c = px[30 * 80 + 40];
        assert!((c[0] - 0.5).abs() < 0.03 && (c[1] - 0.5).abs() < 0.03);
        assert_eq!(cover[0], 0.);
    }
}
