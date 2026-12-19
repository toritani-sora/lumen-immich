//! Compile the still-photo color graph once per render. Each worker reuses a
//! small register file for RGB triplets. Intermediates stay in FP32 until the
//! final output, even across branches, so adding nodes never adds frame buffers.
use crate::{
    effects::{FULL, Work, limit},
    settings::{flag, number},
};
use anyhow::{Context, Result, bail, ensure};
use rayon::prelude::*;
use serde_json::Value;

const MAX_NODES: usize = 32;
const MAX_ID: u64 = (1 << 53) - 1;
type Rgb = [f32; 3];

fn param(v: &Value, key: &str, min: f32, max: f32, default: f32) -> f32 {
    number(v, key, min.into(), max.into(), default.into()) as f32
}

fn coefficients<const N: usize>(v: &Value, default: [f32; N], limit: f32) -> [f32; N] {
    std::array::from_fn(|i| {
        v.get(i)
            .and_then(Value::as_f64)
            .map_or(default[i], |x| (x as f32).clamp(-limit, limit))
    })
}

fn luma([r, g, b]: Rgb) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Hue in degrees, HSV saturation and maximum/minimum channels.
fn hsv([r, g, b]: Rgb) -> (f32, f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    if d <= 1e-8 {
        return (0., 0., max, min);
    }
    let sector = if max == r {
        let s = (g - b) / d;
        if s < 0. { s + 6. } else { s }
    } else if max == g {
        2. + (b - r) / d
    } else {
        4. + (r - g) / d
    };
    (
        sector * 60.,
        if max > 0. { (d / max).min(1.) } else { 0. },
        max,
        min,
    )
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn falloff(distance: f32, soft: f32) -> f32 {
    if distance <= 0. {
        1.
    } else if distance >= soft {
        0.
    } else {
        1. - smooth(distance / soft)
    }
}

struct Qualifier {
    hue: f32,
    width: f32,
    saturation: [f32; 2],
    luma: [f32; 2],
    soft: f32,
    invert: bool,
}

impl Qualifier {
    fn value(&self, rgb: Rgb) -> f32 {
        let rgb = rgb.map(|x| x.clamp(0., 1.));
        let (h, s, _, _) = hsv(rgb);
        let delta = (h - self.hue).abs();
        let h_weight = falloff(delta.min(360. - delta) - self.width, self.soft * 60.);
        let band = |v: f32, [lo, hi]: [f32; 2]| falloff((lo - v).max(v - hi), self.soft);
        let a = h_weight * band(s, self.saturation) * band(luma(rgb), self.luma);
        if self.invert { 1. - a } else { a }
    }
}

enum Shape {
    Circle,
    Rectangle,
    Linear,
}

struct Window {
    shape: Shape,
    center: [f32; 2],
    scale: [f32; 2],
    rotation: (f32, f32),
    soft: f32,
    invert: bool,
}

impl Window {
    fn value(&self, [x, y]: [f32; 2]) -> f32 {
        let (dx, dy) = (x - self.center[0], y - self.center[1]);
        let (sin, cos) = self.rotation;
        let x = (dx * cos + dy * sin) * self.scale[0];
        let y = (dy * cos - dx * sin) * self.scale[1];
        let soft = self.soft;
        let a = match self.shape {
            Shape::Linear if soft == 0. => {
                if x >= 0. {
                    1.
                } else {
                    0.
                }
            }
            Shape::Linear => smooth(0.5 + 0.5 * x / soft),
            Shape::Circle => falloff((x * x + y * y).sqrt() - 1. + soft, soft),
            Shape::Rectangle => falloff(x.abs().max(y.abs()) - 1. + soft, soft),
        };
        if self.invert { 1. - a } else { a }
    }
}

struct Key {
    qualifier: Option<Qualifier>,
    window: Option<Window>,
}

impl Key {
    fn new(params: &Value) -> Self {
        let q = &params["qualifier"];
        let w = &params["window"];
        let qualifier = flag(q, "enabled").then(|| Qualifier {
            hue: param(q, "hue", 0., 360., 0.),
            width: param(q, "width", 0., 180., 30.),
            saturation: [param(q, "sMin", 0., 1., 0.), param(q, "sMax", 0., 1., 1.)],
            luma: [param(q, "lMin", 0., 1., 0.), param(q, "lMax", 0., 1., 1.)],
            soft: param(q, "soft", 0., 1., 0.15),
            invert: flag(q, "invert"),
        });
        let window = flag(w, "enabled").then(|| Window {
            shape: match w["shape"].as_str() {
                Some("rectangle") => Shape::Rectangle,
                Some("linear") => Shape::Linear,
                _ => Shape::Circle,
            },
            center: [param(w, "x", 0., 1., 0.5), param(w, "y", 0., 1., 0.5)],
            scale: [
                1. / param(w, "rx", 0.0001, 2., 0.3),
                1. / param(w, "ry", 0.0001, 2., 0.3),
            ],
            rotation: param(w, "angle", -360., 360., 0.).to_radians().sin_cos(),
            soft: param(w, "soft", 0., 1., 0.15),
            invert: flag(w, "invert"),
        });
        Self { qualifier, window }
    }
    fn value(&self, source: Rgb, pos: [f32; 2]) -> f32 {
        let a = self.window.as_ref().map_or(1., |w| w.value(pos));
        if a == 0. {
            return 0.;
        }
        a * self.qualifier.as_ref().map_or(1., |q| q.value(source))
    }
}

/// Fit the same PCHIP as the editor. Evaluate directly at fractional inputs:
/// an integer lookup between nodes would lose shadow detail.
struct Segment {
    left: f32,
    right: f32,
    polynomial: [f32; 4],
}

struct Curve {
    first: f32,
    last: f32,
    segments: Vec<Segment>,
}

impl Curve {
    fn parse(points: &Value) -> Result<Option<Self>> {
        use crate::tone_curve::{MAX_KNOTS, fit};
        let Some(points) = points.as_array().filter(|p| !p.is_empty()) else {
            return Ok(None);
        };
        ensure!(points.len() <= MAX_KNOTS, "カーブの制御点が多すぎます。");
        let mut buf = [[0.; 3]; MAX_KNOTS];
        for (row, p) in buf.iter_mut().zip(points) {
            row[0] = p[0].as_f64().context("カーブの横軸が無効です。")?;
            row[1] = p[1].as_f64().context("カーブの縦軸が無効です。")?;
        }
        let knots = fit(&mut buf[..points.len()]);
        if knots[0][0] == 0.
            && knots[knots.len() - 1][0] == 1.
            && knots.iter().all(|p| p[0] == p[1])
        {
            return Ok(None);
        }
        let segments = knots
            .windows(2)
            .filter_map(|pair| {
                let [x0, y0, m0] = pair[0];
                let [x1, y1, m1] = pair[1];
                let left = x0 as f32;
                let right = x1 as f32;
                if right == left {
                    return None;
                }
                let (h, dy) = (x1 - x0, y1 - y0);
                let (a, b) = (m0 * h, m1 * h);
                Some(Segment {
                    left,
                    right,
                    polynomial: [y0, a, 3. * dy - 2. * a - b, a + b - 2. * dy].map(|v| v as f32),
                })
            })
            .collect();
        Ok(Some(Self {
            first: knots[0][1] as f32,
            last: knots[knots.len() - 1][1] as f32,
            segments,
        }))
    }

    #[inline]
    fn apply(&self, x: f32) -> f32 {
        let index = self.segments.partition_point(|s| s.right <= x);
        let Some(s) = self.segments.get(index) else {
            return self.last;
        };
        if x < s.left {
            return self.first;
        }
        let t = (x - s.left) / (s.right - s.left);
        let [y, a, b, c] = s.polynomial;
        y + t * (a + t * (b + t * c))
    }
}

struct Cube {
    side: usize,
    values: Vec<Rgb>,
}

impl Cube {
    fn parse(v: &Value) -> Result<Option<Self>> {
        if v.is_null() {
            return Ok(None);
        }
        let side = v["size"]
            .as_u64()
            .filter(|s| (2..=17).contains(s))
            .context("3D LUT のサイズが無効です。")? as usize;
        let data = v["data"]
            .as_array()
            .context("3D LUT データがありません。")?;
        ensure!(
            data.len() == 3 * side.pow(3),
            "3D LUT のデータ数が正しくありません。"
        );
        let mut values = Vec::with_capacity(side.pow(3));
        for p in data.as_chunks::<3>().0 {
            let mut rgb = [0.; 3];
            for (x, v) in rgb.iter_mut().zip(p) {
                *x = v
                    .as_f64()
                    .context("3D LUT の値が無効です。")?
                    .clamp(-65536., 65536.) as f32;
            }
            values.push(rgb)
        }
        Ok(Some(Self { side, values }))
    }
    fn apply(&self, rgb: Rgb) -> Rgb {
        let n = self.side;
        let x = rgb.map(|v| v.clamp(0., 1.) * (n - 1) as f32);
        let [r, g, b] = x.map(|v| (v as usize).min(n - 2));
        let [fr, fg, fb] = [x[0] - r as f32, x[1] - g as f32, x[2] - b as f32];
        let base = r + n * (g + n * b);
        let row = |i| mix(self.values[i], self.values[i + 1], fr);
        let plane = |i| mix(row(i), row(i + n), fg);
        mix(plane(base), plane(base + n * n), fb)
    }
}

/// Six equally spaced hue controls. Hue wraps through red at 360 degrees.
struct HueBands {
    hue: f32,
    changes: [Rgb; 6],
    // Six hues at 50% saturation and again at 100%. The neutral axis stays fixed.
    warp: Option<[[f32; 2]; 12]>,
}

impl HueBands {
    fn new(p: &Value) -> Option<Self> {
        let hue = param(p, "hue", -180., 180., 0.);
        let hh = coefficients(&p["hueHue"], [0.; 6], 100.);
        let hs = coefficients(&p["hueSat"], [0.; 6], 100.);
        let hl = coefficients(&p["hueLum"], [0.; 6], 100.);
        let changes = std::array::from_fn(|i| [hh[i] * 0.6, hs[i] * 0.01, hl[i] * 0.005]);
        let grid = std::array::from_fn(|i| {
            let [angle, sat] = coefficients(&p["warp"][i], [0.; 2], 60.);
            [angle, sat.clamp(-1., 1.)]
        });
        let warp = (grid != [[0.; 2]; 12]).then_some(grid);
        (hue != 0. || changes != [[0.; 3]; 6] || warp.is_some()).then_some(Self {
            hue,
            changes,
            warp,
        })
    }
    fn apply(&self, rgb: Rgb) -> Rgb {
        let (h, saturation, max, min) = hsv(rgb);
        let chroma = max - min;
        if chroma < 1e-8 {
            return rgb;
        }
        let u = h / 60.;
        let i = u as usize % 6;
        let [mut dh, ds, dl] = mix(self.changes[i], self.changes[(i + 1) % 6], u.fract());
        let mut delta = 0.;
        if let Some(grid) = &self.warp {
            let along = |ring: usize, axis: usize| {
                let a = grid[ring + i][axis];
                a + (grid[ring + (i + 1) % 6][axis] - a) * u.fract()
            };
            let across = |axis| {
                let inner = along(0, axis);
                let radius = saturation * 2.;
                if radius <= 1. {
                    inner * radius
                } else {
                    inner + (along(6, axis) - inner) * (radius - 1.)
                }
            };
            dh += across(0);
            delta = (saturation + across(1)).clamp(0., 1.) - saturation;
        }
        if self.hue + dh == 0. && ds == 0. && dl == 0. && delta == 0. {
            return rgb;
        }
        let chroma = chroma + max.max(0.) * delta;
        let min = max - chroma;
        let sector = ((h + self.hue + dh) / 60.).rem_euclid(6.);
        let base = |k: f32| {
            let x = if k >= 6. { k - 6. } else { k };
            min + chroma * ((x - 3.).abs() - 1.).clamp(0., 1.)
        };
        let rotated = [base(sector), base(sector + 4.), base(sector + 2.)];
        let y = luma(rotated);
        rotated.map(|v| v + (v - y) * ds + dl * chroma)
    }
}

struct Primaries {
    slope: Rgb,
    lift: Rgb,
    gamma: Option<Rgb>,
    offset: Rgb,
    contrast: f32,
    pivot: f32,
    shadows: f32,
    highlights: f32,
    saturation: f32,
    vibrance: f32,
}

impl Primaries {
    fn new(p: &Value) -> Self {
        let wheel = |name: &str| {
            let [r, g, b, y] = coefficients(&p[name], [0.; 4], 1.);
            [r + y, g + y, b + y]
        };
        let amount = |name| param(p, name, -100., 100., 0.) * 0.01;
        let lift = wheel("lift");
        let gain = wheel("gain");
        let gamma = wheel("gamma");
        let t = amount("temp") * 0.35;
        let tint = amount("tint") * 0.25;
        let balance = [1. + t + tint * 0.5, 1. - tint, 1. - t + tint * 0.5];
        let exposure = param(p, "exposure", -5., 5., 0.).exp2();
        let slope = std::array::from_fn(|i| exposure * balance[i] * (1. + gain[i] - lift[i]));
        Self {
            slope,
            lift,
            gamma: (gamma != [0.; 3]).then(|| gamma.map(|v| (-v).exp2())),
            offset: wheel("offset"),
            contrast: (2. * amount("contrast")).exp2(),
            pivot: param(p, "pivot", 0., 1., 0.435),
            shadows: amount("shadows") * 0.35,
            highlights: amount("highlights") * 0.35,
            saturation: amount("saturation"),
            vibrance: amount("vibrance"),
        }
    }

    fn apply(&self, color: Rgb) -> Rgb {
        let mut out = std::array::from_fn(|i| color[i] * self.slope[i] + self.lift[i]);
        if let Some(gamma) = self.gamma {
            for (x, g) in out.iter_mut().zip(gamma) {
                if g != 1. {
                    *x = x.abs().powf(g).copysign(*x)
                }
            }
        }
        for (x, offset) in out.iter_mut().zip(self.offset) {
            *x += offset;
            if self.contrast != 1. {
                *x = (*x - self.pivot) * self.contrast + self.pivot
            }
        }
        if self.shadows != 0. || self.highlights != 0. {
            let y = luma(out).clamp(0., 1.);
            let change = self.shadows * (1. - y) * (1. - y) + self.highlights * y * y;
            out = out.map(|x| x + change);
        }
        if self.saturation != 0. || self.vibrance != 0. {
            let y = luma(out);
            let [r, g, b] = out;
            let chroma = (r.max(g).max(b) - r.min(g).min(b)).clamp(0., 1.);
            let strength = (1. + self.saturation) * (1. + self.vibrance * (1. - chroma));
            out = out.map(|x| y + (x - y) * strength);
        }
        out
    }
}

struct Corrector {
    key: Key,
    primaries: Primaries,
    matrix: Option<[Rgb; 3]>,
    bands: Option<HueBands>,
    master: Option<Curve>,
    channels: [Option<Curve>; 3],
    cube: Option<Cube>,
}

impl Corrector {
    fn new(p: &Value) -> Result<Self> {
        ensure!(p.is_null() || p.is_object(), "カラー補正の設定が無効です。");
        let identity = [1., 0., 0., 0., 1., 0., 0., 0., 1.];
        let m = coefficients(&p["rgbMix"], identity, 2.);
        Ok(Self {
            key: Key::new(p),
            primaries: Primaries::new(p),
            matrix: (m != identity)
                .then(|| std::array::from_fn(|i| [m[i * 3], m[i * 3 + 1], m[i * 3 + 2]])),
            bands: HueBands::new(p),
            master: Curve::parse(&p["curve"])?,
            channels: [
                Curve::parse(&p["redCurve"])?,
                Curve::parse(&p["greenCurve"])?,
                Curve::parse(&p["blueCurve"])?,
            ],
            cube: Cube::parse(&p["lut"])?,
        })
    }
    fn process(&self, source: Rgb) -> Rgb {
        let mut out = self.primaries.apply(source);
        if let Some(matrix) = self.matrix {
            let [r, g, b] = out;
            out = matrix.map(|m| m[0] * r + m[1] * g + m[2] * b);
        }
        if let Some(bands) = &self.bands {
            out = bands.apply(out)
        }
        if let Some(curve) = &self.master {
            out = out.map(|v| curve.apply(v))
        }
        for (value, curve) in out.iter_mut().zip(&self.channels) {
            if let Some(curve) = curve {
                *value = curve.apply(*value)
            }
        }
        if let Some(cube) = &self.cube {
            out = cube.apply(out)
        }
        out
    }
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    if t == 1. {
        return b;
    }
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

enum Blend {
    Normal,
    Multiply,
    Screen,
    SoftLight,
}

impl Blend {
    fn combine(&self, a: Rgb, b: Rgb) -> Rgb {
        std::array::from_fn(|i| {
            let (x, y) = (a[i], b[i]);
            match self {
                Self::Normal => y,
                Self::Multiply => x * y,
                Self::Screen => x + y - x * y,
                Self::SoftLight if y <= 0.5 => x - (1. - 2. * y) * x * (1. - x),
                Self::SoftLight => {
                    let d = if x <= 0.25 {
                        ((16. * x - 12.) * x + 4.) * x
                    } else {
                        x.sqrt()
                    };
                    x + (2. * y - 1.) * (d - x)
                }
            }
        })
    }
}

enum Op {
    Corrector(Box<Corrector>),
    Matte(Key),
    Parallel,
    Layer(Blend),
    Pass,
}

struct Step {
    inputs: Vec<usize>,
    destination: usize,
    opacity: f32,
    op: Op,
}

struct Plan {
    steps: Vec<Step>,
    output: usize,
    inspection: Option<(usize, Key)>,
}

fn id(v: &Value) -> Result<u64> {
    v.as_u64()
        .filter(|&n| n <= MAX_ID)
        .context("カラーノードの番号が無効です。")
}

impl Plan {
    fn compile(graph: &Value) -> Result<Self> {
        let nodes = graph["nodes"]
            .as_array()
            .context("カラーノードの形式が無効です。")?;
        ensure!(
            nodes.len() <= MAX_NODES,
            "カラーノードは最大 {MAX_NODES} 個です。"
        );
        let mut ids = vec![0]; // slot zero always holds the ungraded input
        for node in nodes {
            let n = id(&node["id"])?;
            ensure!(!ids.contains(&n), "カラーノードの番号が重複しています。");
            ids.push(n);
        }
        let slot = |value: &Value| -> Result<usize> {
            let n = id(value)?;
            ids.iter()
                .position(|&key| key == n)
                .context("接続先のカラーノードが見つかりません。")
        };
        let output = slot(&graph["output"])?;
        let inspect = if graph["inspect"].as_u64().unwrap_or(0) > 0 {
            slot(&graph["inspect"])?
        } else {
            0
        };
        let mut pending = Vec::with_capacity(nodes.len());
        let mut inspection = None;
        for (index, node) in nodes.iter().enumerate() {
            let refs = node["inputs"]
                .as_array()
                .context("カラーノードの入力が無効です。")?;
            ensure!((1..=MAX_NODES).contains(&refs.len()), "入力数が無効です。");
            let inputs = refs.iter().map(slot).collect::<Result<Vec<_>>>()?;
            let kind = node["type"].as_str().unwrap_or("corrector");
            let opacity = number(node, "mix", 0., 1., 1.) as f32;
            let disabled = node["enabled"] == false || opacity == 0.;
            let op = match kind {
                "corrector" => {
                    ensure!(inputs.len() == 1, "カラー補正には入力が 1 つ必要です。");
                    if inspect == index + 1 {
                        inspection = Some((inspect, Key::new(&node["params"])));
                    }
                    Op::Corrector(Box::new(Corrector::new(&node["params"])?))
                }
                "parallel" => Op::Parallel,
                "layer" => {
                    ensure!(inputs.len() == 2, "レイヤーには入力が 2 つ必要です。");
                    Op::Layer(match node["blend"].as_str().unwrap_or("normal") {
                        "normal" => Blend::Normal,
                        "multiply" => Blend::Multiply,
                        "screen" => Blend::Screen,
                        "softlight" => Blend::SoftLight,
                        _ => bail!("レイヤーの合成方法が無効です。"),
                    })
                }
                _ => bail!("未対応のカラーノードです。"),
            };
            let op = if disabled { Op::Pass } else { op };
            pending.push(Step {
                inputs,
                destination: index + 1,
                opacity,
                op,
            });
        }
        // Resolve every edge, including disconnected and disabled nodes, before
        // pruning unused branches. Otherwise re-enabling a node could reveal a cycle.
        let mut ready = [false; MAX_NODES + 1];
        ready[0] = true;
        let mut steps = Vec::with_capacity(pending.len());
        while !pending.is_empty() {
            let i = pending
                .iter()
                .position(|s| s.inputs.iter().all(|&src| ready[src]))
                .context("カラーノードが循環しています。接続を確認してください。")?;
            let mut s = pending.swap_remove(i);
            ready[s.destination] = true;
            if matches!(s.op, Op::Pass) {
                s.inputs.truncate(1);
            }
            steps.push(s);
        }
        Ok(Self {
            steps,
            output,
            inspection,
        })
    }

    /// Each register is keyed by the original node array index, regardless of
    /// evaluation order. A single pass populates all tiles, even detached nodes.
    fn node_sheet(&self, img: &Work) -> image::RgbImage {
        let (width, height) = img.dimensions();
        let edge = width.max(height);
        let scale = |v: u32| {
            ((u64::from(v) * u64::from(edge.min(128)) + u64::from(edge / 2)) / u64::from(edge))
                .max(1) as u32
        };
        let (w, h) = (scale(width), scale(height));
        let small = image::imageops::thumbnail(img, w, h);
        let mut sheet = image::RgbImage::new(w, h * self.steps.len() as u32);
        let mut regs = [[0.; 3]; MAX_NODES + 1];
        let pixels = sheet.as_mut().as_chunks_mut::<3>().0;
        let stride = (w * h) as usize;
        for (x, y, pixel) in small.enumerate_pixels() {
            regs[0] = pixel.0.map(|v| v / FULL);
            self.evaluate(
                &mut regs,
                [(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32],
            );
            let offset = (y * w + x) as usize;
            for (index, rgb) in regs[1..=self.steps.len()].iter().enumerate() {
                pixels[offset + index * stride] =
                    rgb.map(|v| ((v * 65535.).round() as u16 >> 8) as u8);
            }
        }
        sheet
    }

    /// The sheet always shows color. Apply a requested matte and prune branches
    /// only for the full-size viewer once the small tiles have been collected.
    fn focus(&mut self) {
        if let Some((slot, key)) = self.inspection.take() {
            self.output = slot;
            if let Some(step) = self.steps.iter_mut().find(|s| s.destination == slot) {
                step.op = Op::Matte(key);
                step.opacity = 1.;
            }
        }
        let mut live = [false; MAX_NODES + 1];
        live[self.output] = true;
        for s in self.steps.iter().rev() {
            if live[s.destination] {
                for &src in &s.inputs {
                    live[src] = true;
                }
            }
        }
        self.steps.retain(|s| live[s.destination]);
    }

    #[inline]
    fn evaluate(&self, regs: &mut [Rgb; MAX_NODES + 1], pos: [f32; 2]) -> Rgb {
        for step in &self.steps {
            let source = regs[step.inputs[0]];
            let mut t = step.opacity;
            let result = match &step.op {
                Op::Pass => source,
                Op::Matte(key) => [key.value(source, pos); 3],
                Op::Corrector(c) => {
                    t *= c.key.value(source, pos);
                    if t > 0. { c.process(source) } else { source }
                }
                Op::Layer(mode) => mode.combine(source, regs[step.inputs[1]]),
                Op::Parallel => {
                    let mut sum = [0.; 3];
                    for &input in &step.inputs {
                        for (c, v) in sum.iter_mut().zip(regs[input]) {
                            *c += v;
                        }
                    }
                    sum.map(|v| v / step.inputs.len() as f32)
                }
            };
            // Guard against runaway values in long chains without clipping normal
            // overbright or negative intermediates that later nodes may recover.
            regs[step.destination] = mix(source, result, t).map(|v| v.clamp(-65536., 65536.));
        }
        regs[self.output]
    }
}

/// Validate the complete graph, including bypassed corrections and disconnected
/// branches, before saving or applying a recipe to multiple photos.
pub fn validate_grade_graph(graph: &Value) -> Result<()> {
    if graph.is_null() {
        return Ok(());
    }
    Plan::compile(graph)?;
    Ok(())
}

/// True when the color nodes would leave every pixel as it is.
pub(crate) fn is_noop(graph: &Value) -> bool {
    graph.is_null()
        || flag(graph, "bypass")
        || Plan::compile(graph).is_ok_and(|plan| plan.steps.is_empty())
}

pub(crate) fn apply(
    img: &mut Work,
    graph: &Value,
    thumbs: bool,
) -> Result<Option<image::RgbImage>> {
    let bypass = flag(graph, "bypass");
    if graph.is_null() || (bypass && !thumbs) || img.is_empty() {
        return Ok(None);
    }
    let mut plan = Plan::compile(graph)?;
    let sheet = (thumbs && !plan.steps.is_empty()).then(|| plan.node_sheet(img));
    plan.focus();
    if bypass || plan.steps.is_empty() {
        return Ok(sheet);
    }
    let (w, h) = img.dimensions();
    let scale = [1. / w as f32, 1. / h as f32];
    img.as_mut()
        .par_chunks_exact_mut(3 * w as usize)
        .enumerate()
        .for_each(|(y, row)| {
            let mut regs = [[0.; 3]; MAX_NODES + 1];
            for (x, p) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                regs[0] = p.map(|c| c / FULL);
                let pos = [(x as f32 + 0.5) * scale[0], (y as f32 + 0.5) * scale[1]];
                let out = plan.evaluate(&mut regs, pos);
                // Same output range as the former 16-bit store, without rounding.
                for (c, v) in p.iter_mut().zip(out) {
                    *c = limit(v * FULL);
                }
            }
        });
    Ok(sheet)
}
