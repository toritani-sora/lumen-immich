//! Selection masks: rectangle, lasso, magic wand, quick selection and object
//! selection, and edge refinement for any mask. Coordinates are 0 to 1 of
//! the frame after geometry, so a selection holds at every render size.
use crate::{
    blur::Field,
    effects::{FULL, Work},
    settings::number,
};
use anyhow::{Context, Result};
use rayon::prelude::*;
use serde_json::Value;
use std::collections::VecDeque;

/// Region growing runs at most this many pixels along the long edge, so a
/// 60 MP original takes as long as a preview.
const GROW_EDGE: usize = 1024;

fn pair(v: &Value) -> Option<[f32; 2]> {
    Some([
        v.get(0)?.as_f64()?.clamp(0., 1.) as f32,
        v.get(1)?.as_f64()?.clamp(0., 1.) as f32,
    ])
}

/// `box`: [x0, y0, x1, y1], in any corner order.
pub(crate) fn bounds(m: &Value) -> Option<[f32; 4]> {
    let b = m["box"].as_array()?;
    ensure_len(b, 4)?;
    let v: Vec<f32> = b
        .iter()
        .map(|x| x.as_f64().map(|x| x.clamp(0., 1.) as f32))
        .collect::<Option<_>>()?;
    Some([v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
}

fn ensure_len(a: &[Value], n: usize) -> Option<()> {
    (a.len() == n).then_some(())
}

pub(crate) fn rect(w: usize, h: usize, m: &Value) -> Vec<f32> {
    let Some([x0, y0, x1, y1]) = bounds(m) else {
        return vec![0.; w * h];
    };
    (0..w * h)
        .into_par_iter()
        .map(|i| {
            let x = (i % w) as f32 / w as f32;
            let y = (i / w) as f32 / h as f32;
            f32::from(x >= x0 && x <= x1 && y >= y0 && y <= y1)
        })
        .collect()
}

/// Filled polygon of `points`, even-odd rule.
pub(crate) fn lasso(w: usize, h: usize, m: &Value) -> Vec<f32> {
    let pts: Vec<[f32; 2]> = m["points"]
        .as_array()
        .into_iter()
        .flatten()
        .take(2000)
        .filter_map(pair)
        .map(|[x, y]| [x * w as f32, y * h as f32])
        .collect();
    let mut out = vec![0.; w * h];
    if pts.len() < 3 {
        return out;
    }
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let fy = y as f32 + 0.5;
        let mut xs: Vec<f32> = vec![];
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            if (a[1] <= fy) != (b[1] <= fy) {
                xs.push(a[0] + (fy - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
            }
        }
        xs.sort_by(f32::total_cmp);
        for span in xs.chunks_exact(2) {
            let from = (span[0] - 0.5).ceil().max(0.) as usize;
            let to = ((span[1] - 0.5).floor() as isize).min(w as isize - 1);
            if to >= from as isize {
                row[from..=to as usize].fill(1.);
            }
        }
    });
    out
}

/// A small copy of the frame for region growing, as 0–1 RGB.
struct Small {
    w: usize,
    h: usize,
    px: Vec<[f32; 3]>,
}

impl Small {
    fn new(img: &Work) -> Self {
        let (w, h) = (img.width() as usize, img.height() as usize);
        let step = w.max(h).div_ceil(GROW_EDGE).max(1);
        let (sw, sh) = (w.div_ceil(step), h.div_ceil(step));
        let raw = img.as_raw();
        let px = (0..sw * sh)
            .into_par_iter()
            .map(|i| {
                let (x, y) = ((i % sw) * step, (i / sw) * step);
                let mut sum = [0.; 3];
                let mut n = 0.;
                for v in y..(y + step).min(h) {
                    for u in x..(x + step).min(w) {
                        let o = 3 * (v * w + u);
                        for c in 0..3 {
                            sum[c] += raw[o + c] / FULL;
                        }
                        n += 1.;
                    }
                }
                sum.map(|s| s / n)
            })
            .collect();
        Small { w: sw, h: sh, px }
    }

    fn at(&self, [x, y]: [f32; 2]) -> usize {
        let u = ((x * self.w as f32) as usize).min(self.w - 1);
        let v = ((y * self.h as f32) as usize).min(self.h - 1);
        v * self.w + u
    }

    /// Back to full size, bilinear, so edges are not blocky.
    fn upscale(&self, mask: &[f32], w: usize, h: usize) -> Vec<f32> {
        (0..w * h)
            .into_par_iter()
            .map(|i| {
                let fx = ((i % w) as f32 + 0.5) * self.w as f32 / w as f32 - 0.5;
                let fy = ((i / w) as f32 + 0.5) * self.h as f32 / h as f32 - 0.5;
                let x0 = fx.floor().clamp(0., (self.w - 1) as f32) as usize;
                let y0 = fy.floor().clamp(0., (self.h - 1) as f32) as usize;
                let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
                let (dx, dy) = ((fx - x0 as f32).clamp(0., 1.), (fy - y0 as f32).clamp(0., 1.));
                let g = |x: usize, y: usize| mask[y * self.w + x];
                let top = g(x0, y0) + (g(x1, y0) - g(x0, y0)) * dx;
                let bottom = g(x0, y1) + (g(x1, y1) - g(x0, y1)) * dx;
                top + (bottom - top) * dy
            })
            .collect()
    }
}

/// Distance between colours, roughly perceptual, about 0 to 1.
fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (0.3 * d[0] * d[0] + 0.59 * d[1] * d[1] + 0.11 * d[2] * d[2]).sqrt() * 1.6
}

/// Grows from `seeds` over neighbours within `limit` of the reference colour;
/// `step` also stops at edges sharper than it between neighbours.
fn grow(s: &Small, seeds: &[usize], reference: &[[f32; 3]], limit: f32, step: f32) -> Vec<f32> {
    let mut out = vec![0f32; s.w * s.h];
    let mut queue: VecDeque<usize> = VecDeque::new();
    for &i in seeds {
        if out[i] == 0. {
            out[i] = 1.;
            queue.push_back(i);
        }
    }
    let near = |c: [f32; 3]| reference.iter().any(|r| distance(c, *r) <= limit);
    while let Some(i) = queue.pop_front() {
        let (x, y) = (i % s.w, i / s.w);
        let mut visit = |j: usize| {
            if out[j] == 0. && distance(s.px[i], s.px[j]) <= step && near(s.px[j]) {
                out[j] = 1.;
                queue.push_back(j);
            }
        };
        if x > 0 {
            visit(i - 1);
        }
        if x + 1 < s.w {
            visit(i + 1);
        }
        if y > 0 {
            visit(i - s.w);
        }
        if y + 1 < s.h {
            visit(i + s.w);
        }
    }
    out
}

/// 自動選択: colours near the clicked one, touching it unless `contiguous`
/// is false. `tolerance` 0–100.
pub(crate) fn wand(img: &Work, m: &Value) -> Result<Vec<f32>> {
    let Some(seed) = pair(&m["seed"]) else {
        return Ok(vec![0.; (img.width() * img.height()) as usize]);
    };
    let s = Small::new(img);
    let tol = number(m, "tolerance", 0., 100., 25.) as f32 / 100.;
    let limit = 0.02 + tol * 0.6;
    let i = s.at(seed);
    let reference = [s.px[i]];
    let small = if m["contiguous"] == false {
        s.px.par_iter()
            .map(|c| f32::from(distance(*c, reference[0]) <= limit))
            .collect()
    } else {
        grow(&s, &[i], &reference, limit, f32::INFINITY)
    };
    Ok(s.upscale(&small, img.width() as usize, img.height() as usize))
}

/// クイック選択: painted strokes as seeds; grows over similar colours and
/// stops at edges.
pub(crate) fn quick(img: &Work, m: &Value) -> Result<Vec<f32>> {
    let s = Small::new(img);
    let painted = crate::brush::paint(s.w, s.h, &m["strokes"])?;
    let seeds: Vec<usize> = (0..painted.len()).filter(|&i| painted[i] > 127).collect();
    if seeds.is_empty() {
        return Ok(vec![0.; (img.width() * img.height()) as usize]);
    }
    // A few representative colours of what was painted.
    let stride = (seeds.len() / 48).max(1);
    let reference: Vec<[f32; 3]> = seeds.iter().step_by(stride).map(|&i| s.px[i]).collect();
    let tol = number(m, "tolerance", 0., 100., 25.) as f32 / 100.;
    let small = grow(&s, &seeds, &reference, 0.03 + tol * 0.35, 0.02 + tol * 0.08);
    Ok(s.upscale(&small, img.width() as usize, img.height() as usize))
}

/// オブジェクト選択: the subject model run on the drawn box only.
pub(crate) fn object(img: &Work, m: &Value, ai: impl Fn(&Work) -> Result<Vec<f32>>) -> Result<Vec<f32>> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    // Nothing is selected until a box is drawn.
    let Some([x0, y0, x1, y1]) = bounds(m) else {
        return Ok(vec![0.; w * h]);
    };
    let (l, t) = ((x0 * w as f32) as usize, (y0 * h as f32) as usize);
    let (r, b) = (
        ((x1 * w as f32).ceil() as usize).min(w),
        ((y1 * h as f32).ceil() as usize).min(h),
    );
    if r < l + 8 || b < t + 8 {
        return Ok(vec![0.; w * h]);
    }
    let (cw, ch) = (r - l, b - t);
    let raw = img.as_raw();
    let mut crop = Vec::with_capacity(cw * ch * 3);
    for y in t..b {
        crop.extend_from_slice(&raw[3 * (y * w + l)..3 * (y * w + r)]);
    }
    let part = Work::from_raw(cw as u32, ch as u32, crop).context("範囲が無効です。")?;
    let inner = ai(&part)?;
    let mut out = vec![0.; w * h];
    for y in 0..ch {
        out[(t + y) * w + l..(t + y) * w + r].copy_from_slice(&inner[y * cw..(y + 1) * cw]);
    }
    Ok(out)
}

/// 境界を調整: a guided filter that lets the mask follow the photo's edges
/// (hair, leaves). `refine` 0–100 sets the radius.
pub(crate) fn refine(img: &Work, alpha: &mut [f32], m: &Value) {
    let amount = number(m, "refine", 0., 100., 0.) as f32 / 100.;
    if amount <= 0. {
        return;
    }
    let (w, h) = (img.width() as usize, img.height() as usize);
    let raw = img.as_raw();
    let guide = |i: usize| (raw[3 * i] * 0.299 + raw[3 * i + 1] * 0.587 + raw[3 * i + 2] * 0.114) / FULL;
    let sigma = 1. + amount * w.max(h) as f32 * 0.006;
    let a0 = &*alpha;
    let means = Field::new(w, h, sigma, |i| {
        let (g, p) = (guide(i), a0[i]);
        [g, p, g * g, g * p]
    });
    let eps = 0.0004 + (1. - amount) * 0.004;
    let coef = Field::new(w, h, sigma, |i| {
        let [mg, mp, gg, gp] = means.sample(i);
        let a = (gp - mg * mp) / (gg - mg * mg + eps);
        [a, mp - a * mg]
    });
    alpha.par_iter_mut().enumerate().for_each(|(i, x)| {
        let [a, b] = coef.sample(i);
        *x = (a * guide(i) + b).clamp(0., 1.);
    });
}

/// Feather for the shape selections: a Gaussian of `feather` 0–100.
pub(crate) fn soften(w: usize, h: usize, alpha: &mut [f32], m: &Value) {
    let feather = number(m, "feather", 0., 100., 10.) as f32 / 100.;
    let sigma = feather * w.max(h) as f32 * 0.02;
    if sigma < 0.4 {
        return;
    }
    let a0 = &*alpha;
    let soft = Field::new(w, h, sigma, |i| [a0[i]]);
    alpha
        .par_iter_mut()
        .enumerate()
        .for_each(|(i, a)| *a = soft.sample(i)[0].clamp(0., 1.));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn frame(w: u32, h: u32, f: impl Fn(u32, u32) -> [f32; 3]) -> Work {
        let mut data = vec![];
        for y in 0..h {
            for x in 0..w {
                data.extend(f(x, y).map(|c| c * FULL));
            }
        }
        Work::from_raw(w, h, data).unwrap()
    }

    #[test]
    fn rect_and_lasso_cover_their_area() {
        let r = rect(10, 10, &json!({"box":[0.65,0.65,0.2,0.2]}));
        assert_eq!(r.iter().filter(|a| **a == 1.).count(), 25);
        let l = lasso(10, 10, &json!({"points":[[0,0],[1,0],[0,1]]}));
        let n = l.iter().filter(|a| **a == 1.).count();
        assert!((40..=60).contains(&n), "{n}");
        assert!(lasso(10, 10, &json!({"points":[[0,0],[1,1]]})).iter().all(|a| *a == 0.));
    }

    #[test]
    fn wand_takes_the_clicked_colour_only() {
        // Left half red, right half blue, plus a red square on the right.
        let img = frame(40, 20, |x, y| {
            if x < 20 || (x > 30 && y < 5) {
                [0.9, 0.1, 0.1]
            } else {
                [0.1, 0.2, 0.9]
            }
        });
        let a = wand(&img, &json!({"seed":[0.1,0.5],"tolerance":20})).unwrap();
        assert!(a[10 * 40 + 5] > 0.99 && a[10 * 40 + 25] < 0.01);
        // Contiguous: the separate red square is not reached.
        assert!(a[2 * 40 + 35] < 0.01);
        let all = wand(&img, &json!({"seed":[0.1,0.5],"tolerance":20,"contiguous":false})).unwrap();
        assert!(all[2 * 40 + 35] > 0.99);
    }

    #[test]
    fn quick_grows_from_strokes_and_stops_at_edges() {
        let img = frame(40, 20, |x, _| if x < 20 { [0.8, 0.7, 0.2] } else { [0.2, 0.3, 0.8] });
        let m = json!({"strokes":[{"p":[[0.1,0.5],[0.2,0.5]],"size":0.05}],"tolerance":30});
        let a = quick(&img, &m).unwrap();
        assert!(a[10 * 40 + 18] > 0.99, "{}", a[10 * 40 + 18]);
        assert!(a[10 * 40 + 30] < 0.01);
    }

    #[test]
    fn object_runs_on_the_box_only() {
        let img = frame(20, 20, |_, _| [0.5, 0.5, 0.5]);
        let a = object(&img, &json!({"box":[0.5,0.5,1,1]}), |part| {
            assert_eq!((part.width(), part.height()), (10, 10));
            Ok(vec![1.; 100])
        })
        .unwrap();
        assert_eq!(a.iter().sum::<f32>(), 100.);
        assert_eq!(a[0], 0.);
    }

    #[test]
    fn refine_keeps_range() {
        let img = frame(30, 30, |x, _| if x < 15 { [0.9; 3] } else { [0.1; 3] });
        let mut a: Vec<f32> = (0..900).map(|i| f32::from((i % 30) < 13)).collect();
        refine(&img, &mut a, &json!({"refine":60}));
        assert!(a.iter().all(|x| (0. ..=1.).contains(x)));
        // Pulled toward the photo's edge at x = 15.
        assert!(a[14] > 0.1 && a[17] < 0.05, "{} {}", a[14], a[17]);
    }
}
