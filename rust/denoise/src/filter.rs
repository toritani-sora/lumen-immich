//! Filtering one tile: matching, the twin filters of a group, and averaging.
//!
//! Inside a group everything is in the DCT domain and scaled to unit noise.
//! Functions are inlined into [`tile`] so that all of them are compiled for
//! the widest vectors the processor has.

use crate::{Noise, P, PP, Planes};

/// Patches in a group: first pass (noisy guide), then with an estimate as guide.
const FIRST: usize = 18;
const GROUP: usize = 32;
/// Distance between reference patches, and how far similar ones are searched.
const STEP: usize = 4;
const RADIUS: usize = 16;
/// Passes after the first, the share of the noisy photo each gets back, and
/// the noise level expected in that mixture.
const PASSES: usize = 2;
const BACK: f32 = 0.7;
const VARIANCE: f32 = 0.75 * 0.75;
/// Weight of the filter inside the patch against the one across the group.
const INSIDE: f32 = 0.75;
/// A reference patch is skipped once all its pixels have this many estimates.
const COVER: u16 = 8;
/// Coefficients whose energy in the guide is below this share of the noise are
/// not worth filtering.
const ACTIVE: f32 = 0.05;
/// Common brightness left in a group, in units of the noise. Common colour is
/// set aside altogether, or filters fitted to weak colour would fade it.
const COMMON: f32 = 300.;
/// How much of an outside guide enters the first estimate, and the area over
/// which it is judged. What it took out of the photo, relative to the noise:
/// up to the first it is followed, beyond the second it is not.
const TRUST: f32 = 0.8;
const JUDGED: usize = 5;
const REMOVED: (f32, f32) = (0.75, 1.2);

pub(crate) fn tile(z: &Planes, guide: Option<&Planes>, level: &[Noise]) -> Planes {
    #[cfg(target_arch = "x86_64")]
    {
        #[target_feature(enable = "avx2,fma")]
        fn wide(z: &Planes, guide: Option<&Planes>, level: &[Noise]) -> Planes {
            passes(z, guide, level)
        }
        if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
            // SAFETY: the processor has just been checked for these features.
            return unsafe { wide(z, guide, level) };
        }
    }
    passes(z, guide, level)
}

#[inline(always)]
fn passes(z: &Planes, guide: Option<&Planes>, level: &[Noise]) -> Planes {
    let mut x = pass(z, None, level);
    if let Some(guide) = guide {
        follow(&mut x, guide, z, level);
    }
    for _ in 0..PASSES {
        let d = x.d.iter().zip(&z.d).map(|(a, b)| a + BACK * (b - a)).collect();
        x = pass(&Planes { d, ..*z }, Some(&x), level);
    }
    x
}

/// Move the first estimate towards an outside guide. A network that does not
/// know a texture wipes it out: around such pixels it removed more than the
/// noise can explain, and the estimate stays as it is.
#[inline(always)]
fn follow(x: &mut Planes, guide: &Planes, z: &Planes, level: &[Noise]) {
    let (w, h, r) = (z.w, z.h, JUDGED);
    let unit = PP as f32 / level[0].iter().map(|v| v * v).sum::<f32>();
    // Sums over rectangles, which start in the corner of the tile.
    let mut sum = vec![0f64; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut line = 0.;
        for i in 0..w {
            line += f64::from((z.d[y * w + i] - guide.d[y * w + i]).powi(2) * unit);
            sum[(y + 1) * (w + 1) + i + 1] = sum[y * (w + 1) + i + 1] + line;
        }
    }
    for y in 0..h {
        let (a, b) = (y.saturating_sub(r), (y + r + 1).min(h));
        let (top, bottom) = (&sum[a * (w + 1)..][..w + 1], &sum[b * (w + 1)..][..w + 1]);
        for i in 0..w {
            let (c, d) = (i.saturating_sub(r), (i + r + 1).min(w));
            let removed = (bottom[d] - bottom[c] - top[d] + top[c]) as f32 / ((b - a) * (d - c)) as f32;
            let share = TRUST * ((REMOVED.1 - removed) / (REMOVED.1 - REMOVED.0)).clamp(0., 1.);
            for at in (0..z.c).map(|c| c * w * h + y * w + i) {
                x.d[at] += share * (guide.d[at] - x.d[at]);
            }
        }
    }
}

/// One pass over a tile, guided by an earlier estimate if there is one.
#[inline(always)]
fn pass(z: &Planes, guide: Option<&Planes>, level: &[Noise]) -> Planes {
    let (w, h, c) = (z.w, z.h, z.c);
    let l = c * PP;
    let most = if guide.is_some() { GROUP } else { FIRST };
    let ranges: &[(usize, usize)] = if c == 3 { &[(0, 1), (1, 3)] } else { &[(0, 1)] };
    let m = dct_matrix();
    let mut finder = Finder::new(level);
    let mut pos = Vec::with_capacity(most);
    let mut s = Scratch::new(most, l);
    let (mut x, mut g, mut out) = (vec![0f32; most * l], vec![0f32; most * l], vec![0f32; most * l]);
    let mut weight = vec![0f32; most * c];
    let (mut num, mut den) = (vec![0f32; w * h * c], vec![0f32; w * h * c]);
    let mut count = vec![0u16; w * h];
    let (gx, gy) = (grid(w), grid(h));
    // A coarse grid first, then the points between that are not yet well covered.
    for between in [false, true] {
        for (yi, &y) in gy.iter().enumerate() {
            for (xi, &xx) in gx.iter().enumerate() {
                if ((xi | yi) & 1 != 0) != between
                    || (0..P).all(|i| count[(y + i) * w + xx..][..P].iter().all(|&v| v >= COVER))
                {
                    continue;
                }
                finder.find(guide.unwrap_or(z), xx, y, most, &mut pos);
                let k = pos.len();
                gather(z, &pos, &m, level, &mut x, &mut s.dct);
                if let Some(guide) = guide {
                    gather(guide, &pos, &m, level, &mut g, &mut s.dct);
                }
                // Most of a group's common brightness is set aside, or the
                // rounding errors it causes would exceed a very low noise.
                let guided = if guide.is_some() { &g } else { &x };
                let mut common = [0f32; 3];
                for (cc, o) in common.iter_mut().enumerate().take(c) {
                    let mean = (0..k).map(|j| guided[j * l + cc * PP]).sum::<f32>() / k as f32;
                    let left = if cc == 0 && c != 2 { COMMON } else { 0. };
                    *o = mean - mean.clamp(-left, left);
                }
                shift(&mut x[..k * l], &common, l, -1.);
                if guide.is_some() {
                    shift(&mut g[..k * l], &common, l, -1.);
                }
                for &(ca, cb) in ranges {
                    if guide.is_some() {
                        group(&x, &g, k, l, ca * PP, cb * PP, &mut s, &mut out);
                    } else {
                        first(&x, k, l, ca * PP, cb * PP, &mut s, &mut out);
                    }
                    for (w, v) in weight.chunks_exact_mut(c).zip(&s.weight[..k]) {
                        w[ca..cb].fill(*v);
                    }
                }
                shift(&mut out[..k * l], &common, l, 1.);
                scatter(&out, &pos, &m, level, (w, h), &weight, &mut num, &mut den, &mut s.dct);
                for &o in &pos {
                    for i in 0..P {
                        for v in &mut count[o as usize + i * w..][..P] {
                            *v = v.saturating_add(1);
                        }
                    }
                }
            }
        }
    }
    for (a, b) in num.iter_mut().zip(&den) {
        *a /= b.max(1e-20);
    }
    Planes { w, h, c, d: num }
}

/// Add `f` times a constant per channel to the patches in `x`.
#[inline(always)]
fn shift(x: &mut [f32], common: &[f32; 3], l: usize, f: f32) {
    for r in x.chunks_exact_mut(l) {
        for (v, o) in r.iter_mut().step_by(PP).zip(common) {
            *v += f * o;
        }
    }
}

fn grid(n: usize) -> Vec<usize> {
    let mut v: Vec<usize> = (0..=n - P).step_by(STEP).collect();
    if v[v.len() - 1] != n - P {
        v.push(n - P);
    }
    v
}

/// Finds the patches most similar to a reference patch.
struct Finder {
    weight: Vec<f32>,
    best: Vec<(f32, u32)>,
    line: [f32; 2 * RADIUS + 1],
}

impl Finder {
    fn new(level: &[Noise]) -> Self {
        let weight = level.iter().map(|v| PP as f32 / v.iter().map(|s| s * s).sum::<f32>()).collect();
        Finder { weight, best: Vec::with_capacity((2 * RADIUS + 1).pow(2)), line: [0.; 2 * RADIUS + 1] }
    }

    #[inline(always)]
    fn find(&mut self, g: &Planes, x: usize, y: usize, k: usize, out: &mut Vec<u32>) {
        let (w, h) = (g.w, g.h);
        let n = w * h;
        let (x0, x1) = (x.saturating_sub(RADIUS), (x + RADIUS).min(w - P));
        let (y0, y1) = (y.saturating_sub(RADIUS), (y + RADIUS).min(h - P));
        let nx = x1 - x0 + 1;
        self.best.clear();
        for yy in y0..=y1 {
            let line = &mut self.line[..nx];
            line.fill(0.);
            for i in 0..P {
                let a = &g.d[(y + i) * w + x..][..P];
                let b = &g.d[(yy + i) * w + x0..][..nx + P - 1];
                for j in 0..P {
                    let v = a[j];
                    for (s, q) in line.iter_mut().zip(&b[j..j + nx]) {
                        let d = v - q;
                        *s += d * d;
                    }
                }
            }
            let at = (yy * w + x0) as u32;
            self.best.extend(line.iter().zip(at..).map(|(s, o)| (s * self.weight[0], o)));
        }
        // The reference itself always belongs to its group.
        self.best[(y - y0) * nx + x - x0].0 = -1.;
        if g.c == 3 {
            // Brightness picks the candidates, colour decides between them.
            nearest(&mut self.best, 3 * k);
            for (s, o) in self.best.iter_mut().filter(|b| b.0 >= 0.) {
                for c in 1..3 {
                    let mut t = 0f32;
                    for i in 0..P {
                        let a = &g.d[c * n + (y + i) * w + x..][..P];
                        let b = &g.d[c * n + *o as usize + i * w..][..P];
                        for j in 0..P {
                            let d = a[j] - b[j];
                            t += d * d;
                        }
                    }
                    *s += t * self.weight[c];
                }
            }
        }
        nearest(&mut self.best, k);
        out.clear();
        out.extend(self.best.iter().map(|b| b.1));
    }
}

fn nearest(b: &mut Vec<(f32, u32)>, k: usize) {
    if k < b.len() {
        b.select_nth_unstable_by(k - 1, |a, b| a.0.total_cmp(&b.0));
        b.truncate(k);
    }
}

struct Scratch {
    active: Vec<usize>,
    x: Vec<f32>,
    g: Vec<f32>,
    /// A square matrix as large as the group or its coefficients.
    m: Vec<f32>,
    cov: Vec<f32>,
    cross: Vec<f32>,
    across: Vec<f32>,
    mean: Vec<f32>,
    row: Vec<f32>,
    weight: Vec<f32>,
    dct: [Vec<f32>; 2],
}

impl Scratch {
    fn new(k: usize, l: usize) -> Self {
        let v = |n: usize| vec![0f32; n];
        Scratch {
            active: Vec::with_capacity(l),
            x: v(k * l),
            g: v(k * l),
            m: v((l * l).max(k * k)),
            cov: v(l * l),
            cross: v(l * l),
            across: v(k * l),
            mean: v(l),
            row: v(l),
            weight: v(k),
            dct: [v(PP * k), v(PP * k)],
        }
    }
}

#[inline(always)]
fn add(to: &mut [f32], f: f32, from: &[f32]) {
    for (d, s) in to.iter_mut().zip(from) {
        *d += f * s;
    }
}

/// The first pass has no guide: every patch becomes the combination of its
/// group that an unbiased estimate of the error prefers (with a little noise
/// added in thought, which keeps the equations solvable).
#[inline(always)]
fn first(x: &[f32], k: usize, l: usize, a: usize, b: usize, s: &mut Scratch, out: &mut [f32]) {
    let n = (b - a) as f32;
    let t = &mut s.m[..k * k];
    gram(x, k, l, a, b, t);
    combine(t, k, n * 1.25, n * 0.25);
    apply(t, x, k, l, a, b, out);
    for (w, row) in s.weight.iter_mut().zip(t.chunks_exact(k)) {
        *w = 1. / row.iter().map(|v| v * v).sum::<f32>().max(1e-6);
    }
}

/// The twin filters of a group on the coefficients `a..b`, and their mixture.
/// `x` is the photo, `g` the guide.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn group(x: &[f32], g: &[f32], k: usize, l: usize, a: usize, b: usize, s: &mut Scratch, out: &mut [f32]) {
    let all = b - a;
    let kf = 1. / k as f32;
    s.row[..all].fill(0.);
    s.mean[..all].fill(0.);
    for r in g.chunks_exact(l).take(k) {
        for ((e, m), v) in s.row.iter_mut().zip(&mut s.mean).zip(&r[a..b]) {
            *e += v * v;
            *m += v;
        }
    }
    // Where the guide has (almost) nothing but noise, its mean is the answer.
    s.active.clear();
    for i in 0..all {
        s.mean[i] *= kf;
        if s.row[i] > ACTIVE * VARIANCE * k as f32 {
            s.active.push(i);
        } else {
            for j in 0..k {
                out[j * l + a + i] = s.mean[i];
            }
        }
    }
    let n = s.active.len();
    if n == 0 {
        s.weight[..k].fill(k as f32);
        return;
    }
    for j in 0..k {
        for (q, &i) in s.active.iter().enumerate() {
            s.x[j * n + q] = x[j * l + a + i];
            s.g[j * n + q] = g[j * l + a + i];
        }
    }
    for q in 0..n {
        s.mean[q] = s.mean[s.active[q]];
    }
    let (xs, gs) = (&s.x[..k * n], &s.g[..k * n]);
    // G'G, the guide's second moments, serves both filters.
    let cov = &mut s.cov[..n * n];
    cov.fill(0.);
    for r in gs.chunks_exact(n) {
        for (d, &f) in cov.chunks_exact_mut(n).zip(r) {
            add(d, f, r);
        }
    }

    // Across the group: ridge regression of every patch on all patches.
    let ridge = all as f32 * VARIANCE;
    let across = &mut s.across[..k * n];
    if n < k {
        // The same filter written as G (G'G + ridge)^-1 G' x, with the smaller matrix.
        across.fill(0.);
        let m = &mut s.m[..n * n];
        m.copy_from_slice(cov);
        for i in 0..n {
            m[i * n + i] += ridge;
        }
        invert(m, n, ridge);
        let cross = &mut s.cross[..n * n];
        cross.fill(0.);
        for (gr, xr) in gs.chunks_exact(n).zip(xs.chunks_exact(n)) {
            for (d, &f) in cross.chunks_exact_mut(n).zip(gr) {
                add(d, f, xr);
            }
        }
        for ((gr, o), weight) in gs.chunks_exact(n).zip(across.chunks_exact_mut(n)).zip(&mut s.weight) {
            let t = &mut s.row[..n];
            t.fill(0.);
            for (r, &f) in m.chunks_exact(n).zip(gr) {
                add(t, f, r);
            }
            let (mut diagonal, mut square) = (0f32, 0f32);
            for i in 0..n {
                diagonal += t[i] * gr[i];
                square += t[i] * t[i];
                add(o, t[i], &cross[i * n..i * n + n]);
            }
            *weight = diagonal - ridge * square;
        }
    } else {
        let t = &mut s.m[..k * k];
        gram(gs, k, n, 0, n, t);
        combine(t, k, ridge, ridge);
        apply(t, xs, k, n, 0, n, across);
        for (w, row) in s.weight.iter_mut().zip(t.chunks_exact(k)) {
            *w = row.iter().map(|v| v * v).sum();
        }
    }

    // Inside the patch: a Wiener filter with the group's covariance.
    for i in 0..n {
        let f = s.mean[i];
        for j in 0..n {
            cov[i * n + j] = cov[i * n + j] * kf - f * s.mean[j];
        }
        cov[i * n + i] += VARIANCE;
    }
    invert(cov, n, VARIANCE);
    let kept = (0..n).map(|i| 1. - VARIANCE * cov[i * n + i]).sum::<f32>() / all as f32 + kf;
    for j in 0..k {
        let xr = &xs[j * n..j * n + n];
        let e = &mut s.row[..n];
        e.fill(0.);
        for i in 0..n {
            add(e, (xr[i] - s.mean[i]) * VARIANCE, &cov[i * n..i * n + n]);
        }
        for (q, &i) in s.active.iter().enumerate() {
            out[j * l + a + i] = (1. - INSIDE) * across[j * n + q] + INSIDE * (xr[q] - e[q]);
        }
        // Estimates that kept less noise count for more.
        s.weight[j] = 1. / ((1. - INSIDE) * s.weight[j] + INSIDE * kept).max(1e-4);
    }
}

/// `t <- 1 - s (t + r)^-1`
#[inline(always)]
fn combine(t: &mut [f32], k: usize, s: f32, r: f32) {
    for i in 0..k {
        t[i * k + i] += r;
    }
    invert(t, k, r);
    t.iter_mut().for_each(|v| *v *= -s);
    for i in 0..k {
        t[i * k + i] += 1.;
    }
}

#[inline(always)]
fn apply(t: &[f32], x: &[f32], k: usize, l: usize, a: usize, b: usize, out: &mut [f32]) {
    for j in 0..k {
        let o = &mut out[j * l + a..j * l + b];
        o.fill(0.);
        for i in 0..k {
            add(o, t[i * k + j], &x[i * l + a..i * l + b]);
        }
    }
}

/// Inner products of the rows of `x`.
#[inline(always)]
fn gram(x: &[f32], k: usize, l: usize, a: usize, b: usize, t: &mut [f32]) {
    for i in 0..k {
        for j in 0..=i {
            let (u, u_rest) = x[i * l + a..i * l + b].as_chunks::<8>();
            let (v, v_rest) = x[j * l + a..j * l + b].as_chunks::<8>();
            let rest: f32 = u_rest.iter().zip(v_rest).map(|(p, q)| p * q).sum();
            let mut sum = [0f32; 8];
            for (p, q) in u.iter().zip(v) {
                for z in 0..8 {
                    sum[z] += p[z] * q[z];
                }
            }
            let s = sum.iter().sum::<f32>() + rest;
            t[i * k + j] = s;
            t[j * k + i] = s;
        }
    }
}

/// Inverse of a symmetric matrix, in place. Its eigenvalues are at least
/// `least`, and so are its pivots, unless rounding says otherwise.
#[inline(always)]
fn invert(a: &mut [f32], k: usize, least: f32) {
    let mut pivot = [0f32; 3 * PP];
    let pivot = &mut pivot[..k];
    for p in 0..k {
        let d = 1. / a[p * k + p].max(least);
        pivot.copy_from_slice(&a[p * k..p * k + k]);
        for (i, r) in a.chunks_exact_mut(k).enumerate() {
            if i != p {
                let f = r[p] * d;
                add(r, -f, pivot);
                r[p] = -f;
            }
        }
        for (r, v) in a[p * k..p * k + k].iter_mut().zip(pivot.iter()) {
            *r = v * d;
        }
        a[p * k + p] = d;
    }
}

/// The patches at `pos`, transformed and scaled to unit noise, one per row.
#[inline(always)]
fn gather(g: &Planes, pos: &[u32], m: &[f32; PP], level: &[Noise], out: &mut [f32], dct: &mut [Vec<f32>; 2]) {
    let (w, k, l) = (g.w, pos.len(), g.c * PP);
    let [u, v] = dct;
    for (c, level) in level.iter().enumerate() {
        let plane = &g.d[c * w * g.h..];
        for (q, &o) in pos.iter().enumerate() {
            for i in 0..P {
                let r = &plane[o as usize + i * w..][..P];
                for j in 0..P {
                    u[(i * P + j) * k + q] = r[j];
                }
            }
        }
        dct_many(m, k, u, v, true);
        for i in 0..PP {
            let f = 1. / level[i];
            for (j, s) in u[i * k..i * k + k].iter().enumerate() {
                out[j * l + c * PP + i] = s * f;
            }
        }
    }
}

/// Undo [`gather`] and add the patches to the weighted average.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn scatter(
    x: &[f32],
    pos: &[u32],
    m: &[f32; PP],
    level: &[Noise],
    (w, h): (usize, usize),
    weight: &[f32],
    num: &mut [f32],
    den: &mut [f32],
    dct: &mut [Vec<f32>; 2],
) {
    let (k, channels) = (pos.len(), level.len());
    let l = channels * PP;
    let [u, v] = dct;
    for (c, level) in level.iter().enumerate() {
        for j in 0..k {
            for (i, s) in x[j * l + c * PP..][..PP].iter().enumerate() {
                u[i * k + j] = s * level[i];
            }
        }
        dct_many(m, k, u, v, false);
        for (j, &o) in pos.iter().enumerate() {
            let f = weight[j * channels + c];
            for i in 0..P {
                let at = c * w * h + o as usize + i * w;
                let (a, b) = (&mut num[at..at + P], &mut den[at..at + P]);
                for q in 0..P {
                    a[q] += f * u[(i * P + q) * k + j];
                    b[q] += f;
                }
            }
        }
    }
}

/// Orthonormal DCT, one basis function per row.
pub(crate) fn dct_matrix() -> [f32; PP] {
    let p = P as f64;
    std::array::from_fn(|n| {
        let (i, j) = ((n / P) as f64, (n % P) as f64);
        let s = if i == 0. { (1. / p).sqrt() } else { (2. / p).sqrt() };
        (s * (std::f64::consts::PI * (j + 0.5) * i / p).cos()) as f32
    })
}

/// The 2-D DCT (or its inverse) of `k` patches at once; `b` holds one row of
/// `k` values per pixel. Mirrored samples are paired, which halves the work.
#[inline(always)]
fn dct_many(m: &[f32; PP], k: usize, b: &mut [f32], t: &mut [f32], forward: bool) {
    const HALF: usize = P / 2;
    const { assert!(P.is_multiple_of(2)) };
    for (along, over) in [(1, P), (P, 1)] {
        t[..PP * k].fill(0.);
        for o in 0..P {
            let at = |i: usize| (o * over + i * along) * k;
            // The even basis functions see the sums, the odd ones the differences.
            let side = |i: usize, j: usize| at(if i & 1 == 0 { j } else { P - 1 - j });
            if forward {
                for j in 0..HALF {
                    butterfly(b, at(j), at(P - 1 - j), k);
                }
            }
            for i in 0..P {
                for j in 0..HALF {
                    let (from, to) = if forward { (side(i, j), at(i)) } else { (at(i), side(i, j)) };
                    add(&mut t[to..to + k], m[i * P + j], &b[from..from + k]);
                }
            }
            if !forward {
                for j in 0..HALF {
                    butterfly(t, at(j), at(P - 1 - j), k);
                }
            }
        }
        b[..PP * k].copy_from_slice(&t[..PP * k]);
    }
}

/// `(u, v) <- (u + v, u - v)` for the rows of `k` values at `u < v`.
#[inline(always)]
fn butterfly(b: &mut [f32], u: usize, v: usize, k: usize) {
    let (a, c) = b.split_at_mut(v);
    for (x, y) in a[u..u + k].iter_mut().zip(&mut c[..k]) {
        (*x, *y) = (*x + *y, *x - *y);
    }
}
