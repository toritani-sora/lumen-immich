//! Layers that bring their own pixels: text, shapes and painting.
//!
//! All of them are kept as instructions (letters, outlines, brush strokes) in
//! parts of the canvas and drawn anew for every size, so a preview and the
//! full-size export show the same picture, and everything stays editable.
use crate::{
    fx::{self, tools::Px},
    layers::hex,
    settings::{flag, number},
};
use rayon::prelude::*;
use serde_json::Value;
use zeno::{Command, Placement, Vector};

/// `static/draw.json` as it is, for the screens: the tools, shapes and bends
/// with their ranges and defaults.
pub const CATALOG: &str = include_str!("../../../../static/draw.json");

pub mod paint;
mod repair;
pub mod reshape;
pub mod shape;
pub mod text;
pub mod warp;
pub(crate) use repair::plain as complete;

/// A layer's own pixels (0..1) and how much of each pixel they cover.
pub(crate) struct Sheet {
    pub w: usize,
    pub h: usize,
    pub px: Vec<Px>,
    pub a: Vec<f32>,
}
impl Sheet {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            px: vec![[0.; 3]; w * h],
            a: vec![0.; w * h],
        }
    }
    /// Lay one colour over pixel `i`.
    #[inline]
    pub fn over(px: &mut Px, a: &mut f32, c: Px, k: f32) {
        if k <= 0. {
            return;
        }
        let all = k + *a * (1. - k);
        for (p, c) in px.iter_mut().zip(c) {
            *p += (c - *p) * (k / all);
        }
        *a = all;
    }
    /// Lay ink over the sheet where a mask made by [`fill`] is.
    pub fn ink(&mut self, mask: &[u8], at: Placement, ink: &Ink, k: f32) {
        let (mw, w) = (at.width as i64, self.w as i64);
        if mw == 0 || at.height == 0 {
            return;
        }
        self.px
            .par_chunks_mut(self.w)
            .zip(self.a.par_chunks_mut(self.w))
            .enumerate()
            .for_each(|(y, (px, a))| {
                let my = y as i64 - i64::from(at.top);
                if my < 0 || my >= i64::from(at.height) {
                    return;
                }
                let row = &mask[(my * mw) as usize..((my + 1) * mw) as usize];
                let x0 = i64::from(at.left).max(0);
                let x1 = (i64::from(at.left) + mw).min(w);
                for x in x0..x1 {
                    let m = row[(x - i64::from(at.left)) as usize];
                    if m > 0 {
                        let (c, alpha) = ink.at(x as f32 + 0.5, y as f32 + 0.5);
                        Self::over(
                            &mut px[x as usize],
                            &mut a[x as usize],
                            c,
                            f32::from(m) / 255. * alpha * k,
                        );
                    }
                }
            });
    }
}

/// What an area is filled with: a colour, a gradient or a pattern.
pub(crate) struct Ink {
    kind: Kind,
    /// Colour, position and opacity, sorted by position.
    stops: Vec<(f32, Px, f32)>,
    /// The middle of the gradient, its direction and its length in pixels.
    mid: (f32, f32),
    dir: (f32, f32),
    half: f32,
    back: Option<(Px, f32)>,
    motif: String,
}
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    Linear,
    Radial,
    Angle,
    Reflected,
    Diamond,
    Pattern,
}
pub const GRADIENTS: [&str; 5] = ["linear", "radial", "angle", "reflected", "diamond"];
pub const PATTERNS: [&str; 6] = ["stripe", "dot", "check", "grid", "seigaiha", "asanoha"];

impl Ink {
    pub fn plain(c: Px) -> Self {
        Self {
            kind: Kind::Plain,
            stops: vec![(0., c, 1.)],
            mid: (0., 0.),
            dir: (1., 0.),
            half: 1.,
            back: None,
            motif: String::new(),
        }
    }
    /// Read a fill for a box of `w` × `h` pixels around (cx, cy) that is
    /// turned by `turn`. `short` is the canvas's shorter edge.
    pub fn new(
        v: &Value,
        (cx, cy): (f32, f32),
        (w, h): (f32, f32),
        turn: (f32, f32),
        short: f32,
    ) -> Self {
        let color = |k: &str| v[k].as_str().and_then(hex).map(|c| c.map(|v| v / 65535.));
        let c1 = color("color").unwrap_or([0.; 3]);
        let c2 = color("color2");
        let kind = match v["type"].as_str() {
            Some("solid") => Kind::Plain,
            Some("linear") => Kind::Linear,
            Some("radial") => Kind::Radial,
            Some("angle") => Kind::Angle,
            Some("reflected") => Kind::Reflected,
            Some("diamond") => Kind::Diamond,
            Some("pattern") => Kind::Pattern,
            // Fills made before 1.14 have a second colour and no type.
            _ if c2.is_some() => Kind::Linear,
            _ => Kind::Plain,
        };
        if kind == Kind::Plain {
            return Self::plain(c1);
        }
        let mut stops: Vec<(f32, Px, f32)> = v["stops"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| {
                Some((
                    s[0].as_f64()?.clamp(0., 100.) as f32 / 100.,
                    s[1].as_str().and_then(hex)?.map(|v| v / 65535.),
                    s[2].as_f64().unwrap_or(100.).clamp(0., 100.) as f32 / 100.,
                ))
            })
            .collect();
        if stops.len() < 2 {
            let clear = 1. - number(v, "clear", 0., 100., 0.) as f32 / 100.;
            stops = vec![(0., c1, 1.), (1., c2.unwrap_or(c1), clear)];
        }
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        if flag(v, "reverse") {
            stops = stops
                .into_iter()
                .rev()
                .map(|(t, c, a)| (1. - t, c, a))
                .collect();
        }
        let scale = number(v, "scale", 1., 400., 100.) as f32 / 100.;
        let (sn, cs) = (number(v, "angle", -180., 180., 90.) as f32)
            .to_radians()
            .sin_cos();
        let half = match kind {
            Kind::Linear | Kind::Reflected => (cs * w).abs().max(1.) * 0.5 + (sn * h).abs() * 0.5,
            Kind::Pattern => short * 0.05,
            _ => w.max(h).max(1.) * 0.5,
        } * scale;
        // The box's own turn comes on top of the gradient's.
        let (ts, tc) = turn;
        let off = (
            number(v, "x", -100., 100., 0.) as f32 / 100. * w,
            number(v, "y", -100., 100., 0.) as f32 / 100. * h,
        );
        Self {
            kind,
            mid: (cx + off.0 * tc - off.1 * ts, cy + off.0 * ts + off.1 * tc),
            dir: (cs * tc - sn * ts, sn * tc + cs * ts),
            half: half.max(0.5),
            back: (!flag(v, "open")).then(|| (c2.unwrap_or([1.; 3]), 1.)),
            motif: v["pattern"].as_str().unwrap_or("dot").to_owned(),
            stops,
        }
    }
    /// Colour and opacity at a point of the canvas.
    pub fn at(&self, x: f32, y: f32) -> (Px, f32) {
        if self.kind == Kind::Plain {
            return (self.stops[0].1, self.stops[0].2);
        }
        let (dx, dy) = (x - self.mid.0, y - self.mid.1);
        let along = dx * self.dir.0 + dy * self.dir.1;
        let across = dy * self.dir.0 - dx * self.dir.1;
        let t = match self.kind {
            Kind::Linear => along / (2. * self.half) + 0.5,
            Kind::Reflected => (along / self.half).abs(),
            Kind::Radial => dx.hypot(dy) / self.half,
            Kind::Diamond => (along.abs() + across.abs()) / self.half,
            Kind::Angle => (across.atan2(along) / std::f32::consts::TAU).rem_euclid(1.),
            _ => {
                let size = self.half * 2.;
                let k = fx::pattern(&self.motif, along / size, across / size, 1. / size);
                let c = self.stops[0].1;
                return match self.back {
                    Some((back, _)) => (fx::tools::mix(back, c, k), 1.),
                    None => (c, k),
                };
            }
        }
        .clamp(0., 1.);
        let next = self.stops.partition_point(|s| s.0 < t);
        if next == 0 {
            return (self.stops[0].1, self.stops[0].2);
        }
        let Some(b) = self.stops.get(next) else {
            let s = self.stops[self.stops.len() - 1];
            return (s.1, s.2);
        };
        let a = self.stops[next - 1];
        let k = (t - a.0) / (b.0 - a.0).max(1e-6);
        (fx::tools::mix(a.1, b.1, k), a.2 + (b.2 - a.2) * k)
    }
}

/// A fill layer: the whole canvas in one colour, gradient or pattern.
pub(crate) fn flood(w: usize, h: usize, v: &Value) -> Sheet {
    let (wf, hf) = (w as f32, h as f32);
    let ink = Ink::new(v, (wf / 2., hf / 2.), (wf, hf), (0., 1.), wf.min(hf));
    let mut out = Sheet::new(w, h);
    out.px
        .par_iter_mut()
        .zip(out.a.par_iter_mut())
        .enumerate()
        .for_each(|(i, (px, a))| {
            let at = ink.at((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
            (*px, *a) = at;
        });
    out
}

pub(crate) fn valid_ink(v: &Value) -> bool {
    let num = |x: &Value, lo: f64, hi: f64| x.as_f64().is_some_and(|n| (lo..=hi).contains(&n));
    let color = |x: &Value| x.as_str().and_then(hex).is_some();
    v.as_object().is_some_and(|o| {
        o.iter().all(|(k, x)| match k.as_str() {
            "color" | "color2" => color(x),
            "angle" => num(x, -180., 180.),
            "type" => x
                .as_str()
                .is_some_and(|t| matches!(t, "solid" | "pattern") || GRADIENTS.contains(&t)),
            "pattern" => x.as_str().is_some_and(|t| PATTERNS.contains(&t)),
            "scale" => num(x, 1., 400.),
            "clear" => num(x, 0., 100.),
            "x" | "y" => num(x, -100., 100.),
            "reverse" | "open" => x.is_boolean(),
            "stops" => x.as_array().is_some_and(|l| {
                l.len() <= 16
                    && l.iter().all(|s| {
                        num(&s[0], 0., 100.)
                            && color(&s[1])
                            && (s[2].is_null() || num(&s[2], 0., 100.))
                    })
            }),
            _ => false,
        })
    })
}

/// The mask of a filled or stroked outline, no larger than it has to be.
pub(crate) fn fill<'a>(
    path: &[Command],
    style: impl Into<zeno::Style<'a>>,
    w: usize,
    h: usize,
) -> (Vec<u8>, Placement) {
    // Outlines far beyond the canvas would need masks of their own size.
    let far = path.iter().any(|c| {
        let out = |v: &Vector| {
            !v.x.is_finite()
                || !v.y.is_finite()
                || v.x.abs() > 20. * w as f32 + 1e4
                || v.y.abs() > 20. * h as f32 + 1e4
        };
        match c {
            Command::MoveTo(a) | Command::LineTo(a) => out(a),
            Command::QuadTo(a, b) => out(a) || out(b),
            Command::CurveTo(a, b, c) => out(a) || out(b) || out(c),
            Command::Close => false,
        }
    });
    if far || path.is_empty() {
        return (Vec::new(), Placement::default());
    }
    let mut at = Placement {
        left: 0,
        top: 0,
        width: w as u32,
        height: h as u32,
    };
    let mut mask = vec![0; w * h];
    zeno::Mask::new(path)
        .style(style)
        .size(w as u32, h as u32)
        .render_into(&mut mask, None);
    // Only the rows that hold ink are worth walking over later.
    let used = |y: usize| mask[y * w..(y + 1) * w].iter().any(|v| *v > 0);
    let Some(first) = (0..h).find(|y| used(*y)) else {
        return (Vec::new(), Placement::default());
    };
    let last = (first..h).rev().find(|y| used(*y)).unwrap_or(first);
    at.top = first as i32;
    at.height = (last + 1 - first) as u32;
    (mask[first * w..(last + 1) * w].to_vec(), at)
}

/// Move every point of an outline. A map that bends needs short pieces, which
/// replace the curves.
pub(crate) fn mapped(
    path: &[Command],
    bends: bool,
    to: impl Fn(f32, f32) -> (f32, f32),
) -> Vec<Command> {
    let go = |v: Vector| {
        let (x, y) = to(v.x, v.y);
        Vector::new(x, y)
    };
    let mut out = Vec::with_capacity(path.len());
    let (mut start, mut last) = (Vector::ZERO, Vector::ZERO);
    let pieces = |out: &mut Vec<Command>, from: Vector, end: Vector, f: &dyn Fn(f32) -> Vector| {
        let (a, b, m) = (go(from), go(end), go(f(0.5)));
        let len = (m.x - a.x).hypot(m.y - a.y) + (b.x - m.x).hypot(b.y - m.y);
        let n = ((len / 3.) as usize).clamp(2, 200);
        for i in 1..=n {
            out.push(Command::LineTo(go(f(i as f32 / n as f32))));
        }
    };
    let mix =
        |a: Vector, b: Vector, t: f32| Vector::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
    for c in path {
        match *c {
            Command::MoveTo(p) => {
                out.push(Command::MoveTo(go(p)));
                (start, last) = (p, p);
            }
            Command::LineTo(p) => {
                if bends {
                    pieces(&mut out, last, p, &|t| mix(last, p, t));
                } else {
                    out.push(Command::LineTo(go(p)));
                }
                last = p;
            }
            Command::QuadTo(a, p) => {
                if bends {
                    pieces(&mut out, last, p, &|t| {
                        mix(mix(last, a, t), mix(a, p, t), t)
                    });
                } else {
                    out.push(Command::QuadTo(go(a), go(p)));
                }
                last = p;
            }
            Command::CurveTo(a, b, p) => {
                if bends {
                    pieces(&mut out, last, p, &|t| {
                        let (x, y, z) = (mix(last, a, t), mix(a, b, t), mix(b, p, t));
                        mix(mix(x, y, t), mix(y, z, t), t)
                    });
                } else {
                    out.push(Command::CurveTo(go(a), go(b), go(p)));
                }
                last = p;
            }
            Command::Close => {
                if bends && (last.x != start.x || last.y != start.y) {
                    pieces(&mut out, last, start, &|t| mix(last, start, t));
                }
                out.push(Command::Close);
                last = start;
            }
        }
    }
    out
}

/// A line around an outline: colour, width, position and dashes.
pub(crate) struct Line {
    color: Px,
    width: f32,
    side: i8,
    dash: Vec<f32>,
    round: bool,
    k: f32,
}
impl Line {
    /// `width` is in thousandths of the shorter edge.
    pub fn new(v: &Value, short: f32) -> Option<Self> {
        let width = number(v, "width", 0., 200., 4.) as f32 / 1000. * short;
        if !v.is_object() || width <= 0. {
            return None;
        }
        let on = number(v, "dash", 0., 20., 0.) as f32;
        let gap = number(v, "gap", 0., 20., 2.) as f32;
        Some(Self {
            color: v["color"]
                .as_str()
                .and_then(hex)
                .unwrap_or([0.; 3])
                .map(|v| v / 65535.),
            width: width.max(0.4),
            side: match v["side"].as_str() {
                Some("inside") => -1,
                Some("outside") => 1,
                _ => 0,
            },
            dash: if on > 0. && gap > 0. {
                vec![on * width, gap * width]
            } else {
                Vec::new()
            },
            round: v["corner"] != "miter",
            k: number(v, "opacity", 0., 100., 100.) as f32 / 100.,
        })
    }
    /// Draw the line on the sheet. `area` is the filled outline, which a line
    /// on one side needs.
    pub fn draw(&self, sheet: &mut Sheet, path: &[Command], area: Option<&(Vec<u8>, Placement)>) {
        let side = if area.is_some() { self.side } else { 0 };
        let width = if side == 0 {
            self.width
        } else {
            self.width * 2.
        };
        let mut stroke = zeno::Stroke::new(width);
        stroke.join(if self.round {
            zeno::Join::Round
        } else {
            zeno::Join::Miter
        });
        stroke.miter_limit(12.);
        stroke.cap(if self.round {
            zeno::Cap::Round
        } else {
            zeno::Cap::Butt
        });
        if !self.dash.is_empty() {
            stroke.dash(&self.dash, 0.);
        }
        let (mut mask, at) = fill(path, stroke, sheet.w, sheet.h);
        if let Some((area, place)) = area.filter(|_| side != 0) {
            let w = at.width as usize;
            for (i, m) in mask.iter_mut().enumerate() {
                let y = (i / w.max(1)) as i32 + at.top - place.top;
                let inside = if y < 0 || y >= place.height as i32 {
                    0
                } else {
                    area[y as usize * place.width as usize + i % w]
                };
                let keep = if side < 0 { inside } else { 255 - inside };
                *m = (u16::from(*m) * u16::from(keep) / 255) as u8;
            }
        }
        sheet.ink(&mask, at, &Ink::plain(self.color), self.k);
    }
}
pub(crate) fn valid_line(v: &Value) -> bool {
    let num = |x: &Value, lo: f64, hi: f64| x.as_f64().is_some_and(|n| (lo..=hi).contains(&n));
    v.as_object().is_some_and(|o| {
        o.iter().all(|(k, x)| match k.as_str() {
            "color" => x.as_str().and_then(hex).is_some(),
            "width" => num(x, 0., 200.),
            "dash" | "gap" => num(x, 0., 20.),
            "opacity" => num(x, 0., 100.),
            "side" => matches!(x.as_str(), Some("inside" | "outside" | "center")),
            "corner" => matches!(x.as_str(), Some("round" | "miter")),
            _ => false,
        })
    })
}

/// The box of a layer that has one, in parts of the canvas: middle, size and
/// angle. Text only knows its box after it has been laid out.
pub fn layer_box(layer: &Value, w: usize, h: usize) -> Option<[f64; 5]> {
    if layer["kind"] == "text" {
        return text::layout_box(&layer["text"], w, h);
    }
    let v = &layer["shape"];
    (layer["kind"] == "shape" && v.is_object()).then(|| {
        [
            number(v, "x", -3., 4., 0.5),
            number(v, "y", -3., 4., 0.5),
            number(v, "w", 0., 8., 0.4),
            number(v, "h", 0., 8., 0.3),
            number(v, "angle", -180., 180., 0.),
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Map, json};

    /// Every value that the controls in `list` can give: the default, and the
    /// ends of its range or each of its choices.
    fn values(list: &Value) -> Vec<(String, Vec<Value>)> {
        list.as_array()
            .unwrap()
            .iter()
            .map(|p| {
                if let Some(a) = p.as_array() {
                    return (
                        a[0].as_str().unwrap().into(),
                        vec![a[5].clone(), a[2].clone(), a[3].clone()],
                    );
                }
                let all = if let Some(r) = p["range"].as_array() {
                    vec![p["def"].clone(), r[0].clone(), r[1].clone()]
                } else if p["choices"] == "blends" {
                    vec![json!("multiply")]
                } else if let Some(c) = p["choices"].as_array() {
                    c.iter().map(|c| c[0].clone()).filter(|c| c != "").collect()
                } else if p["color"].is_string() {
                    vec![p["color"].clone()]
                } else {
                    vec![json!(p["flag"].as_bool().unwrap())]
                };
                (p["key"].as_str().unwrap().into(), all)
            })
            .collect()
    }
    fn all_fit(list: &Value, fits: impl Fn(Value) -> bool) {
        for (key, all) in values(list) {
            for v in all {
                let one = Value::Object(Map::from_iter([(key.clone(), v)]));
                assert!(fits(one.clone()), "{one}");
            }
        }
    }
    fn names(list: &Value) -> Vec<&str> {
        list.as_array()
            .unwrap()
            .iter()
            .map(|v| v[0].as_str().or(v["id"].as_str()).unwrap())
            .collect()
    }
    fn same(list: Vec<&str>, own: &[&str]) {
        let (mut a, mut b) = (list, own.to_vec());
        a.sort_unstable();
        b.sort_unstable();
        assert_eq!(a, b);
    }

    #[test]
    fn the_screens_offer_what_the_engine_draws() {
        let c: Value = serde_json::from_str(CATALOG).unwrap();
        same(names(&c["tools"]), &paint::TOOLS);
        same(names(&c["shapes"]), &shape::SHAPES);
        same(names(&c["warp"][0]["choices"]), &warp::STYLES);
        same(names(&c["reshapes"]), &reshape::TYPES);
        same(names(&c["liquify"]["tools"]), &reshape::BRUSHES);
        same(names(&c["channels"]), &crate::layers::CHANNELS);
        let face: Vec<&str> = c["face"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| names(&g[1]))
            .collect();
        same(face, &reshape::FACE);
        all_fit(&c["ink"], |v| valid_ink(&v));
        all_fit(&c["line"], |v| valid_line(&v));
        all_fit(&c["warp"], |v| warp::valid(&v));
        all_fit(&c["text"], |v| text::valid(&v));
        all_fit(&c["shape"], |v| shape::valid(&v));
        all_fit(&c["radii"], |v| shape::valid(&v));
        all_fit(&c["free"], |v| reshape::valid(&v));
        all_fit(&c["liquify"]["params"], |v| {
            reshape::valid(&json!({"strokes": [v]}))
        });
        for t in c["tools"].as_array().unwrap() {
            all_fit(&t["params"], |v| paint::valid(&json!({"strokes": [v]})));
            if t["more"].is_array() {
                all_fit(&t["more"], |v| paint::valid(&json!({"strokes": [v]})));
            }
            if t["ink"].is_array() {
                all_fit(&t["ink"], |v| valid_ink(&v));
            }
        }
        let part = |list: &Value, kind: &str, slot: &str| {
            all_fit(list, |v| {
                let mut l = json!({"kind": kind});
                l[slot] = v;
                crate::validate_layers(&json!([l])).is_ok()
            });
        };
        part(&c["image"], "image", "image");
        all_fit(&c["channel"], |mut v| {
            v["kind"] = json!("channel");
            let l = json!([{"kind": "adjust", "mask": {"parts": [v]}}]);
            crate::validate_layers(&l).is_ok()
        });
        all_fit(&c["scale"], |v| {
            crate::validate_canvas("contentScale", &v).is_ok()
        });
        all_fit(&c["canvas"], |v| {
            crate::validate_canvas("canvas", &v).is_ok()
        });
    }
}
