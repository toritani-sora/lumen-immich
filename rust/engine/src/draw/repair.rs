//! Filling holes in a picture from what is around them.
use crate::fx::tools::{Pic, Px, hash};
use lightcraft_inpaint::{CompleteParams, complete, membrane_fill};
use rayon::prelude::*;

/// The longest side a hole is worked out at. The structure is found there,
/// the pixels themselves are copied at full size.
const WORK: usize = 420;

/// Continue values into the hole as smoothly as possible.
pub(crate) fn even(p: &Pic, hole: &[bool]) -> Pic {
    let flat: Vec<f32> = p.px.iter().flatten().copied().collect();
    let out = membrane_fill(p.w, p.h, 3, &flat, hole);
    Pic {
        w: p.w,
        h: p.h,
        px: out.as_chunks::<3>().0.to_vec(),
    }
}

fn smaller(p: &Pic, hole: &[bool], step: usize) -> (Pic, Vec<bool>) {
    let (w, h) = (p.w.div_ceil(step), p.h.div_ceil(step));
    let cells: Vec<(Px, bool)> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x0, y0) = (i % w * step, i / w * step);
            let mut sum = [0.; 3];
            let mut n = 0.;
            let mut gone = false;
            for y in y0..(y0 + step).min(p.h) {
                for x in x0..(x0 + step).min(p.w) {
                    let j = y * p.w + x;
                    if hole[j] {
                        gone = true;
                    } else {
                        for (s, v) in sum.iter_mut().zip(p.px[j]) {
                            *s += v;
                        }
                        n += 1.;
                    }
                }
            }
            (sum.map(|s| s / f32::max(n, 1.)), gone)
        })
        .collect();
    let (px, small) = cells.into_iter().unzip();
    (Pic { w, h, px }, small)
}

/// For every hole pixel of the finished small picture, where the most similar
/// known patch is. Good places spread to the neighbours, then chance tries
/// others nearby.
fn likeness(p: &Pic, hole: &[bool], seed: u32) -> Vec<[i32; 2]> {
    const R: i32 = 3;
    let (w, h) = (p.w as i32, p.h as i32);
    // Patches that lie wholly in the known part.
    let mut sum = vec![0u32; (p.w + 1) * (p.h + 1)];
    for y in 0..p.h {
        for x in 0..p.w {
            sum[(y + 1) * (p.w + 1) + x + 1] = u32::from(hole[y * p.w + x])
                + sum[y * (p.w + 1) + x + 1]
                + sum[(y + 1) * (p.w + 1) + x]
                - sum[y * (p.w + 1) + x];
        }
    }
    let known = |x: i32, y: i32| {
        if x < R || y < R || x >= w - R || y >= h - R {
            return false;
        }
        let at = |x: i32, y: i32| sum[y as usize * (p.w + 1) + x as usize];
        at(x + R + 1, y + R + 1) + at(x - R, y - R) == at(x - R, y + R + 1) + at(x + R + 1, y - R)
    };
    let cost = |x: i32, y: i32, u: i32, v: i32, best: f32| -> f32 {
        let mut d = 0.;
        for j in -R..=R {
            for i in -R..=R {
                let a = p.get((x + i) as isize, (y + j) as isize);
                let b = p.px[((v + j) * w + u + i) as usize];
                d += (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2);
            }
            if d >= best {
                return f32::MAX;
            }
        }
        d
    };
    let mut to: Vec<[i32; 2]> = (0..p.w * p.h)
        .map(|i| [(i % p.w) as i32, (i / p.w) as i32])
        .collect();
    let mut have = vec![f32::MAX; p.w * p.h];
    let cells: Vec<usize> = (0..hole.len()).filter(|i| hole[*i]).collect();
    for pass in 0..5u32 {
        let order: Box<dyn Iterator<Item = &usize>> = if pass % 2 == 0 {
            Box::new(cells.iter())
        } else {
            Box::new(cells.iter().rev())
        };
        let back = if pass % 2 == 0 { -1 } else { 1 };
        for &i in order {
            let (x, y) = ((i % p.w) as i32, (i / p.w) as i32);
            let (mut best, mut at) = (have[i], to[i]);
            let mut offer = |u: i32, v: i32| {
                if known(u, v) {
                    let d = cost(x, y, u, v, best);
                    if d < best {
                        (best, at) = (d, [u, v]);
                    }
                }
            };
            for (dx, dy) in [(back, 0), (0, back)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx >= 0 && ny >= 0 && nx < w && ny < h {
                    let j = (ny * w + nx) as usize;
                    if have[j] < f32::MAX {
                        offer(to[j][0] - dx, to[j][1] - dy);
                    }
                }
            }
            let tries = if pass == 0 { 40 } else { 14 };
            let mut reach = w.max(h) as f32;
            for k in 0..tries {
                let r = |n: u32| hash(x + k * 97, y, seed + pass * 31 + n) * 2. - 1.;
                let from = if have[i] < f32::MAX || k > tries / 2 {
                    to[i]
                } else {
                    [x, y]
                };
                offer(
                    from[0] + (r(1) * reach) as i32,
                    from[1] + (r(2) * reach) as i32,
                );
                if pass > 0 {
                    reach = (reach * 0.65).max(2.);
                }
            }
            have[i] = best;
            to[i] = at;
        }
    }
    to
}

/// What has to be added to the filled hole so that its rim meets the picture
/// around it: the difference between a known pixel and the one that lies
/// beside the copied one, fading out into the hole.
fn seam(p: &Pic, hole: &[bool], to: &[[i32; 2]]) -> Pic {
    let (w, h) = (p.w as i32, p.h as i32);
    let known = |x: i32, y: i32| {
        (0..w).contains(&x) && (0..h).contains(&y) && !hole[(y * w + x) as usize]
    };
    let mut d = Pic {
        w: p.w,
        h: p.h,
        px: vec![[0.; 3]; p.w * p.h],
    };
    // How far each cell of the hole is from its rim.
    let mut far = vec![0f32; p.w * p.h];
    let mut inner = hole.to_vec();
    for i in (0..hole.len()).filter(|i| hole[*i]) {
        let (x, y) = (i as i32 % w, i as i32 / w);
        let (ox, oy) = (to[i][0] - x, to[i][1] - y);
        let mut sum = [0.; 3];
        let mut n = 0.;
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (u, v) = (x + dx, y + dy);
            if known(u, v) && known(u + ox, v + oy) {
                let a = p.px[(v * w + u) as usize];
                let b = p.px[((v + oy) * w + u + ox) as usize];
                for (s, (a, b)) in sum.iter_mut().zip(a.iter().zip(b)) {
                    *s += a - b;
                }
                n += 1.;
            }
        }
        if n > 0. {
            d.px[i] = sum.map(|s| s / n);
            inner[i] = false;
        } else {
            far[i] = f32::MAX;
        }
    }
    if inner.iter().all(|i| !*i) {
        return d;
    }
    let mut out = even(&d, &inner);
    for back in [false, true] {
        for k in 0..far.len() {
            let i = if back { far.len() - 1 - k } else { k };
            let (x, y) = (i as i32 % w, i as i32 / w);
            let s = if back { 1 } else { -1 };
            for (dx, dy) in [(s, 0), (0, s)] {
                let (u, v) = (x + dx, y + dy);
                if (0..w).contains(&u) && (0..h).contains(&v) {
                    far[i] = far[i].min(far[(v * w + u) as usize] + 1.);
                }
            }
        }
    }
    let reach = w.max(h) as f32 * 0.05;
    for (c, (far, hole)) in out.px.iter_mut().zip(far.iter().zip(hole)) {
        let k = if *hole { (-far / reach).exp() } else { 0. };
        *c = c.map(|v| v * k);
    }
    out
}

/// [`content`] with the usual choice.
pub(crate) fn plain(p: &Pic, hole: &[bool]) -> Pic {
    content(p, hole, 1)
}

/// 塗りつぶし（周囲の内容から）: replace the hole by texture and structure
/// found in the rest of the picture.
pub(crate) fn content(p: &Pic, hole: &[bool], seed: u32) -> Pic {
    if !hole.iter().any(|h| *h) || hole.iter().all(|h| *h) {
        return p.clone();
    }
    let step = p.w.max(p.h).div_ceil(WORK).max(1);
    let (small, gone) = smaller(p, hole, step);
    let flat: Vec<f32> = small.px.iter().flatten().copied().collect();
    let params = CompleteParams {
        seed: u64::from(seed) + 1,
        ..CompleteParams::default()
    };
    let Some(done) = complete(small.w, small.h, 3, &flat, &gone, &params) else {
        return even(p, hole);
    };
    let done = Pic {
        w: small.w,
        h: small.h,
        px: done.as_chunks::<3>().0.to_vec(),
    };
    let to = likeness(&done, &gone, seed);
    let meet = seam(&small, &gone, &to);
    if step == 1 {
        return done.map(|x, y, c| {
            let d = meet.px[y * done.w + x];
            [0, 1, 2].map(|k| (c[k] + d[k]).clamp(0., 1.))
        });
    }
    // Copy real pixels from where the small picture found its likeness, and
    // keep the small picture's colours.
    let soft = done.blur(1.2);
    let s = step as f32;
    // What lies in the hole now must not show through at its rim.
    let base = p.map(|x, y, c| {
        if hole[y * p.w + x] {
            done.at((x as f32 + 0.5) / s, (y as f32 + 0.5) / s)
        } else {
            c
        }
    });
    let mut out = p.clone();
    out.px.par_iter_mut().enumerate().for_each(|(i, c)| {
        if !hole[i] {
            return;
        }
        let (x, y) = ((i % p.w) as f32 + 0.5, (i / p.w) as f32 + 0.5);
        let (cx, cy) = (x / s - 0.5, y / s - 0.5);
        let (fx, fy) = (cx.floor(), cy.floor());
        let mut sum = [0.; 3];
        let mut total = 0.;
        for (ox, oy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let gx = (fx as i32 + ox).clamp(0, done.w as i32 - 1);
            let gy = (fy as i32 + oy).clamp(0, done.h as i32 - 1);
            let k = (1. - (cx - gx as f32).abs()).max(0.) * (1. - (cy - gy as f32).abs()).max(0.);
            // The middle of a cell wins, so fine detail is not averaged away.
            let k = k.powi(6);
            if k <= 0. {
                continue;
            }
            let [u, v] = to[gy as usize * done.w + gx as usize];
            let from = (
                x + (u - gx) as f32 * s,
                y + (v - gy) as f32 * s,
            );
            let sharp = base.at(from.0, from.1);
            let blurry = soft.at(from.0 / s, from.1 / s);
            let here = soft.at(x / s, y / s);
            for (n, sum) in sum.iter_mut().enumerate() {
                *sum += (sharp[n] - blurry[n] + here[n]) * k;
            }
            total += k;
        }
        let new = if total > 0. {
            sum.map(|v| v / total)
        } else {
            done.at(x / s, y / s)
        };
        let d = meet.at(x / s, y / s);
        *c = [0, 1, 2].map(|k| (new[k] + d[k]).clamp(0., 1.));
    });
    out
}

/// Lay `patch` over `under` inside the mask so that no edge shows: the
/// difference at the rim is evened out across the patch.
pub(crate) fn blend_in(under: &Pic, patch: &Pic, mask: &[f32]) -> Pic {
    let hole: Vec<bool> = mask.iter().map(|m| *m > 0.).collect();
    // The difference is smooth, so a small version of it is enough.
    let step = under.w.max(under.h).div_ceil(256).max(1);
    let diff = Pic {
        w: under.w,
        h: under.h,
        px: under
            .px
            .iter()
            .zip(&patch.px)
            .map(|(a, b)| [0, 1, 2].map(|k| a[k] - b[k]))
            .collect(),
    };
    let (small, gone) = smaller(&diff, &hole, step);
    if gone.iter().all(|g| *g) {
        return patch.clone();
    }
    let flat = even(&small, &gone);
    let s = step as f32;
    patch.map(|x, y, c| {
        let d = flat.at((x as f32 + 0.5) / s, (y as f32 + 0.5) / s);
        [0, 1, 2].map(|k| (c[k] + d[k]).clamp(0., 1.))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stripes(w: usize, h: usize, period: f32) -> Pic {
        Pic {
            w,
            h,
            px: (0..w * h)
                .map(|i| {
                    let v = 0.5 + 0.4 * ((i % w) as f32 / period * std::f32::consts::TAU).sin();
                    [v, v * 0.8, 0.3 + (i / w) as f32 / h as f32 * 0.2]
                })
                .collect(),
        }
    }

    #[test]
    fn a_hole_is_filled_from_its_surroundings() {
        for size in [160, 900] {
            let p = stripes(size, size * 3 / 4, size as f32 / 16.);
            let hole: Vec<bool> = (0..p.px.len())
                .map(|i| {
                    let (x, y) = (i % p.w, i / p.w);
                    x.abs_diff(p.w / 2) < size / 12 && y.abs_diff(p.h / 2) < size / 12
                })
                .collect();
            let mut broken = p.clone();
            for (c, h) in broken.px.iter_mut().zip(&hole) {
                if *h {
                    *c = [1., 0., 0.];
                }
            }
            let out = content(&broken, &hole, 1);
            let (mut err, mut n) = (0., 0.);
            for (i, h) in hole.iter().enumerate() {
                if *h {
                    err += (out.px[i][0] - p.px[i][0]).abs();
                    n += 1.;
                } else {
                    assert_eq!(out.px[i], broken.px[i]);
                }
            }
            assert!(err / n < 0.08, "{size}: {}", err / n);
        }
    }

    #[test]
    fn a_patch_takes_the_brightness_around_it() {
        let under = Pic {
            w: 60,
            h: 60,
            px: vec![[0.7; 3]; 3600],
        };
        let patch = Pic {
            w: 60,
            h: 60,
            px: vec![[0.2; 3]; 3600],
        };
        let mask: Vec<f32> = (0..3600)
            .map(|i| f32::from((i % 60usize).abs_diff(30) < 10 && (i / 60usize).abs_diff(30) < 10))
            .collect();
        let out = blend_in(&under, &patch, &mask);
        assert!((out.px[30 * 60 + 30][0] - 0.7).abs() < 0.02);
    }
}
