//! Shape layers: rectangles, ellipses, stars, arrows and free outlines.
use super::{Ink, Line, Sheet, fill, mapped, valid_ink, valid_line, warp, warp::Place};
use crate::settings::{flag, number};
use serde_json::Value;
use std::f32::consts::{PI, TAU};
use zeno::{Command, Fill, Vector};

pub const SHAPES: [&str; 13] = [
    "rect", "ellipse", "polygon", "star", "line", "arrow", "heart", "bubble", "cross", "check",
    "ring", "drop", "path",
];
/// Outlines in one drawn path, and points in one of them, at most.
const MAX_PARTS: usize = 40;
const MAX_POINTS: usize = 2000;

fn v(x: f32, y: f32) -> Vector {
    Vector::new(x, y)
}
fn polygon(points: &[(f32, f32)]) -> Vec<Command> {
    let mut out: Vec<Command> = points.iter().map(|p| Command::LineTo(v(p.0, p.1))).collect();
    if let Some(p) = points.first() {
        out[0] = Command::MoveTo(v(p.0, p.1));
        out.push(Command::Close);
    }
    out
}
/// A closed outline with rounded corners.
fn rounded(points: &[(f32, f32)], r: f32) -> Vec<Command> {
    if r <= 0. {
        return polygon(points);
    }
    let n = points.len();
    let mut out = Vec::new();
    for i in 0..n {
        let (a, p, b) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
        let toward = |q: (f32, f32)| {
            let (dx, dy) = (q.0 - p.0, q.1 - p.1);
            let len = dx.hypot(dy).max(1e-6);
            (dx / len, dy / len, len)
        };
        let (ua, ub) = (toward(a), toward(b));
        // How far from the corner a circle of radius r touches both sides.
        let half = ((ua.0 * ub.0 + ua.1 * ub.1).clamp(-1., 1.).acos() / 2.).max(0.05);
        let d = (r / half.tan()).min(ua.2 / 2.).min(ub.2 / 2.);
        let (s, e) = (
            v(p.0 + ua.0 * d, p.1 + ua.1 * d),
            v(p.0 + ub.0 * d, p.1 + ub.1 * d),
        );
        // Four thirds of the tangent of a quarter of the arc.
        let k = 1. - 4. / 3. * ((PI - 2. * half) / 4.).tan() * half.tan();
        out.push(if i == 0 {
            Command::MoveTo(s)
        } else {
            Command::LineTo(s)
        });
        out.push(Command::CurveTo(
            v(p.0 + ua.0 * d * k, p.1 + ua.1 * d * k),
            v(p.0 + ub.0 * d * k, p.1 + ub.1 * d * k),
            e,
        ));
    }
    out.push(Command::Close);
    out
}
fn ellipse(rx: f32, ry: f32, back: bool) -> Vec<Command> {
    let k = 0.552_284_8;
    let s = if back { -1. } else { 1. };
    let p = |x: f32, y: f32| v(x * rx, y * ry * s);
    vec![
        Command::MoveTo(p(1., 0.)),
        Command::CurveTo(p(1., k), p(k, 1.), p(0., 1.)),
        Command::CurveTo(p(-k, 1.), p(-1., k), p(-1., 0.)),
        Command::CurveTo(p(-1., -k), p(-k, -1.), p(0., -1.)),
        Command::CurveTo(p(k, -1.), p(1., -k), p(1., 0.)),
        Command::Close,
    ]
}

/// The outline around the middle of the box, in pixels, and whether it closes
/// into an area.
pub(crate) fn outline(s: &Value, w: f32, h: f32, short: f32) -> (Vec<Command>, bool) {
    let n = |k: &str, lo, hi, def| number(s, k, lo, hi, def) as f32;
    let (a, b) = (w / 2., h / 2.);
    let r = n("radius", 0., 100., 0.) / 100. * a.min(b);
    let ring = |sides: usize, inner: Option<f32>| -> Vec<(f32, f32)> {
        let count = if inner.is_some() { sides * 2 } else { sides };
        (0..count)
            .map(|i| {
                let t = i as f32 / count as f32 * TAU - PI / 2.;
                let k = match inner {
                    Some(k) if i % 2 == 1 => k,
                    _ => 1.,
                };
                (t.cos() * a * k, t.sin() * b * k)
            })
            .collect()
    };
    let path = match s["type"].as_str().unwrap_or("rect") {
        "ellipse" => ellipse(a, b, false),
        "polygon" => rounded(&ring(n("sides", 3., 60., 6.) as usize, None), r),
        "star" => rounded(
            &ring(
                n("sides", 3., 60., 5.) as usize,
                Some(n("inner", 5., 100., 45.) / 100.),
            ),
            r,
        ),
        "line" => return (vec![Command::MoveTo(v(-a, 0.)), Command::LineTo(v(a, 0.))], false),
        "arrow" => {
            let head = (n("head", 5., 100., 40.) / 100. * w).min(w);
            let bar = b * n("bar", 5., 100., 40.) / 100.;
            let mut p = vec![(a - head, -b), (a, 0.), (a - head, b), (a - head, bar)];
            if flag(s, "both") {
                let head = head.min(a);
                p = vec![
                    (a - head, -b),
                    (a, 0.),
                    (a - head, b),
                    (a - head, bar),
                    (head - a, bar),
                    (head - a, b),
                    (-a, 0.),
                    (head - a, -b),
                    (head - a, -bar),
                    (a - head, -bar),
                ];
            } else {
                p.extend([(-a, bar), (-a, -bar), (a - head, -bar)]);
            }
            rounded(&p, r * 0.3)
        }
        "heart" => {
            let p = |x: f32, y: f32| v(x * a, y * b);
            vec![
                Command::MoveTo(p(0., 1.)),
                Command::CurveTo(p(-0.35, 0.62), p(-1., 0.25), p(-1., -0.38)),
                Command::CurveTo(p(-1., -0.76), p(-0.78, -1.), p(-0.5, -1.)),
                Command::CurveTo(p(-0.24, -1.), p(-0.06, -0.84), p(0., -0.62)),
                Command::CurveTo(p(0.06, -0.84), p(0.24, -1.), p(0.5, -1.)),
                Command::CurveTo(p(0.78, -1.), p(1., -0.76), p(1., -0.38)),
                Command::CurveTo(p(1., 0.25), p(0.35, 0.62), p(0., 1.)),
                Command::Close,
            ]
        }
        "bubble" => {
            // The tail takes the lowest fifth of the box.
            let low = b * 0.6;
            let at = n("tail", 0., 100., 25.) / 100. * w - a;
            let wide = a * 0.14;
            let left = (at - wide).clamp(-a * 0.8, a * 0.8 - wide * 2.);
            let corner = if s["radius"].is_null() {
                a.min(low) * 0.35
            } else {
                r.min(low)
            };
            let box_ = [(-a, -b), (a, -b), (a, low), (-a, low)];
            let mut p = rounded(&box_, corner);
            p.extend(polygon(&[
                (left, low - 1.),
                (left + wide * 2., low - 1.),
                (at - wide * 0.4, b),
            ]));
            p
        }
        "cross" => {
            let t = n("bar", 5., 100., 34.) / 100.;
            let (x, y) = (a * t, b * t);
            rounded(
                &[
                    (-x, -b),
                    (x, -b),
                    (x, -y),
                    (a, -y),
                    (a, y),
                    (x, y),
                    (x, b),
                    (-x, b),
                    (-x, y),
                    (-a, y),
                    (-a, -y),
                    (-x, -y),
                ],
                r * 0.3,
            )
        }
        "check" => rounded(
            &[
                (-a, 0.1 * b),
                (-0.72 * a, -0.25 * b),
                (-0.28 * a, 0.35 * b),
                (0.7 * a, -b),
                (a, -0.68 * b),
                (-0.26 * a, b),
            ],
            r * 0.2,
        ),
        "ring" => {
            let k = n("inner", 5., 95., 60.) / 100.;
            let mut p = ellipse(a, b, false);
            p.extend(ellipse(a * k, b * k, true));
            p
        }
        "drop" => {
            let p = |x: f32, y: f32| v(x * a, y * b);
            vec![
                Command::MoveTo(p(0., -1.)),
                Command::CurveTo(p(0.12, -0.55), p(1., -0.1), p(1., 0.38)),
                Command::CurveTo(p(1., 0.74), p(0.55, 1.), p(0., 1.)),
                Command::CurveTo(p(-0.55, 1.), p(-1., 0.74), p(-1., 0.38)),
                Command::CurveTo(p(-1., -0.1), p(-0.12, -0.55), p(0., -1.)),
                Command::Close,
            ]
        }
        "path" => return drawn(&s["paths"], w, h),
        _ => {
            let own = |k: &str| match s[k].as_f64() {
                Some(x) => x.clamp(0., 100.) as f32 / 100. * a.min(b),
                None => r,
            };
            let corners = ["r1", "r2", "r3", "r4"].map(own);
            corner_box(a, b, corners)
        }
    };
    let _ = short;
    (path, true)
}

/// A box with a radius for each corner, clockwise from the top left.
fn corner_box(a: f32, b: f32, r: [f32; 4]) -> Vec<Command> {
    if r.iter().all(|r| *r <= 0.) {
        return polygon(&[(-a, -b), (a, -b), (a, b), (-a, b)]);
    }
    let k = 1. - 0.552_284_8;
    let [p, q, s, t] = r;
    vec![
        Command::MoveTo(v(-a + p, -b)),
        Command::LineTo(v(a - q, -b)),
        Command::CurveTo(v(a - q * k, -b), v(a, -b + q * k), v(a, -b + q)),
        Command::LineTo(v(a, b - s)),
        Command::CurveTo(v(a, b - s * k), v(a - s * k, b), v(a - s, b)),
        Command::LineTo(v(-a + t, b)),
        Command::CurveTo(v(-a + t * k, b), v(-a, b - t * k), v(-a, b - t)),
        Command::LineTo(v(-a, -b + p)),
        Command::CurveTo(v(-a, -b + p * k), v(-a + p * k, -b), v(-a + p, -b)),
        Command::Close,
    ]
}

/// Outlines drawn with the pen: a list of `{closed, points}` whose points are
/// `[x, y]` or `[x, y, inX, inY, outX, outY]` in parts of the box, the handles
/// counted from their point.
fn drawn(parts: &Value, w: f32, h: f32) -> (Vec<Command>, bool) {
    let mut out = Vec::new();
    let mut area = false;
    for part in parts.as_array().into_iter().flatten().take(MAX_PARTS) {
        let points: Vec<[f32; 6]> = part["points"]
            .as_array()
            .into_iter()
            .flatten()
            .take(MAX_POINTS)
            .filter_map(|p| {
                let n = |i: usize| p[i].as_f64().map(|v| v as f32);
                let (x, y) = ((n(0)? - 0.5) * w, (n(1)? - 0.5) * h);
                let side = |i: usize| {
                    (
                        n(i).unwrap_or(0.) * w,
                        n(i + 1).unwrap_or(0.) * h,
                    )
                };
                let (i, o) = (side(2), side(4));
                Some([x, y, x + i.0, y + i.1, x + o.0, y + o.1])
            })
            .collect();
        if points.len() < 2 {
            continue;
        }
        let closed = flag(part, "closed");
        area |= closed;
        out.push(Command::MoveTo(v(points[0][0], points[0][1])));
        let join = |out: &mut Vec<Command>, p: [f32; 6], q: [f32; 6]| {
            let straight = p[4] == p[0] && p[5] == p[1] && q[2] == q[0] && q[3] == q[1];
            out.push(if straight {
                Command::LineTo(v(q[0], q[1]))
            } else {
                Command::CurveTo(v(p[4], p[5]), v(q[2], q[3]), v(q[0], q[1]))
            });
        };
        for pair in points.windows(2) {
            join(&mut out, pair[0], pair[1]);
        }
        if closed {
            join(&mut out, points[points.len() - 1], points[0]);
            out.push(Command::Close);
        }
    }
    (out, area)
}

/// The outline on the canvas.
pub(crate) fn on_canvas(s: &Value, w: usize, h: usize) -> (Vec<Command>, bool, Place) {
    let short = w.min(h) as f32;
    let place = Place::new(s, w, h);
    let (path, area) = outline(s, place.w, place.h, short);
    let path = mapped(&path, place.warp.is_some(), |x, y| place.point(x, y));
    (path, area, place)
}

/// How much of each pixel the shape covers, for masks.
pub(crate) fn cover(s: &Value, w: usize, h: usize) -> Vec<f32> {
    let (path, _, _) = on_canvas(s, w, h);
    let (mask, at) = fill(&path, rule(s), w, h);
    let mut out = vec![0.; w * h];
    let from = at.top.max(0) as usize * w;
    for (o, m) in out[from..].iter_mut().zip(&mask) {
        *o = f32::from(*m) / 255.;
    }
    out
}
fn rule(s: &Value) -> Fill {
    // Overlapping outlines leave holes only where that was asked for.
    if flag(s, "holes") {
        Fill::EvenOdd
    } else {
        Fill::NonZero
    }
}

pub(crate) fn draw(s: &Value, w: usize, h: usize) -> Sheet {
    let mut sheet = Sheet::new(w, h);
    let short = w.min(h) as f32;
    let (path, area, place) = on_canvas(s, w, h);
    let body = area.then(|| fill(&path, rule(s), w, h));
    if let Some((mask, at)) = &body
        && s["fill"].is_object()
    {
        let ink = Ink::new(
            &s["fill"],
            (place.cx, place.cy),
            (place.w, place.h),
            place.turn,
            short,
        );
        sheet.ink(mask, *at, &ink, 1.);
    }
    if let Some(line) = Line::new(&s["line"], short) {
        line.draw(&mut sheet, &path, body.as_ref());
    }
    sheet
}

pub(crate) fn valid(v: &Value) -> bool {
    let num = |x: &Value, lo: f64, hi: f64| x.as_f64().is_some_and(|n| (lo..=hi).contains(&n));
    v.as_object().is_some_and(|o| {
        o.iter().all(|(k, x)| match k.as_str() {
            "type" => x.as_str().is_some_and(|s| SHAPES.contains(&s)),
            "x" | "y" => num(x, -3., 4.),
            "w" | "h" => num(x, 0., 8.),
            "angle" => num(x, -180., 180.),
            "flip" | "flipY" | "both" | "holes" => x.is_boolean(),
            "radius" | "r1" | "r2" | "r3" | "r4" | "tail" => num(x, 0., 100.),
            "sides" => num(x, 3., 60.),
            "inner" | "head" | "bar" => num(x, 5., 100.),
            "fill" => x.is_null() || valid_ink(x),
            "line" => x.is_null() || valid_line(x),
            "warp" => x.is_null() || warp::valid(x),
            "paths" => valid_paths(x),
            _ => false,
        })
    })
}
pub(crate) fn valid_paths(v: &Value) -> bool {
    v.as_array().is_some_and(|l| {
        l.len() <= MAX_PARTS
            && l.iter().all(|p| {
                p.as_object().is_some_and(|o| {
                    o.iter().all(|(k, x)| match k.as_str() {
                        "closed" => x.is_boolean(),
                        "points" => x.as_array().is_some_and(|l| {
                            l.len() <= MAX_POINTS
                                && l.iter().all(|p| {
                                    p.as_array().is_some_and(|p| {
                                        matches!(p.len(), 2 | 6)
                                            && p.iter().all(|n| {
                                                n.as_f64().is_some_and(|n| n.abs() <= 50.)
                                            })
                                    })
                                })
                        }),
                        _ => false,
                    })
                })
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn area(s: Value) -> f32 {
        cover(&s, 200, 160).iter().sum()
    }

    #[test]
    fn shapes_cover_what_they_should() {
        let at = |kind: &str| json!({"type": kind, "x": 0.5, "y": 0.5, "w": 0.5, "h": 0.5});
        assert!((area(at("rect")) - 8000.).abs() < 40.);
        assert!((area(at("ellipse")) - PI / 4. * 8000.).abs() < 60.);
        let mut round = at("rect");
        round["radius"] = json!(100);
        assert!((area(round) - (8000. - (4. - PI) * 40. * 40.)).abs() < 60.);
        let mut turned = at("rect");
        turned["angle"] = json!(30);
        assert!((area(turned) - 8000.).abs() < 60.);
        let mut ring = at("ring");
        ring["inner"] = json!(50);
        assert!((area(ring) - PI / 4. * 8000. * 0.75).abs() < 60.);
        for kind in SHAPES.iter().filter(|k| !matches!(**k, "line" | "path")) {
            let a = area(at(kind));
            assert!(a > 1200. && a < 8100., "{kind}: {a}");
        }
    }

    #[test]
    fn a_line_can_stay_on_one_side() {
        let base = json!({"type": "rect", "x": 0.5, "y": 0.5, "w": 0.5, "h": 0.5,
            "line": {"color": "#ff0000", "width": 25, "side": "inside"}});
        let sheet = draw(&base, 200, 160);
        let sum: f32 = sheet.a.iter().sum();
        assert!((sum - (8000. - 92. * 72.)).abs() < 60., "{sum}");
        assert!(sheet.a[30 * 200 + 100] == 0.);
    }

    #[test]
    fn a_drawn_path_with_handles_curves() {
        let s = json!({"type": "path", "x": 0.5, "y": 0.5, "w": 0.5, "h": 0.5, "paths": [
            {"closed": true, "points": [[0, 1, 0, 0, 0, -1], [1, 1, 0, -1, 0, 0]]}]});
        let a = area(s.clone());
        // Six tenths of the box, as for any such arch.
        assert!((a - 4800.).abs() < 40., "{a}");
        assert!(valid(&s));
        assert!(!valid(&json!({"type": "blob"})));
    }
}
