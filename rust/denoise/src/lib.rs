//! Lumen's noise reduction.
//!
//! Like BM3D it works on groups of similar patches, but it replaces BM3D's
//! fixed transforms and thresholds with filters fitted to each group, and its
//! assumption of uniform white noise with a noise model measured from the photo:
//!
//! 1. **Noise model** ([`noise`]). Curves make the noise equally strong at
//!    every brightness; its strength is then measured for every DCT coefficient
//!    of brightness and colour, knowing how demosaicing spreads sensor noise.
//! 2. **Twin filters** ([`group`]). Each group is filtered twice from the same
//!    statistics: *across* its patches (ridge regression of every patch on the
//!    others) and *inside* the patch (a Wiener filter with the group's
//!    covariance). The two make different errors, so their mixture beats both.
//! 3. **Feedback**. A first estimate guides the matching and the filters of the
//!    next pass, which also gets back a share of the noisy photo.
//! 4. **Scale fusion** ([`denoise`]). The same steps at half and quarter size
//!    remove blotches wider than a patch; only the smooth part of the coarser
//!    result is merged, so fine detail is never touched by it.
//!
//! No learned weights and no GPU are needed, so it runs the same everywhere.
//! Where a neural network's result is at hand, it can take part as a `guide`:
//! it steers the matching and the filters, but every pixel still comes from the
//! photo, and where the network took more than noise it is not followed.

mod filter;
mod noise;

use filter::tile;
use noise::{Curves, floor, levels, spectra};
use rayon::prelude::*;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
};

/// Side of a patch. Everything below is sized for it.
const P: usize = 6;
const PP: usize = P * P;
/// Tiles are filtered independently, each with a margin, and cross-faded.
const TILE: usize = 512;
const PAD: usize = 32;
const FADE: usize = 16;
/// Noise level of every DCT coefficient of a channel.
type Noise = [f32; PP];
/// Colour noise above this level is filtered from half size on.
const COARSE_COLOUR: f32 = 0.055;
/// Noise below this level (half a step of an 8-bit picture) cannot be seen.
const LEAST: f32 = 0.002;
/// Full, half and quarter size.
const SCALES: u32 = 3;
/// Share of the brightness noise that stays, and its strength at most. A texture
/// whose detail is lost looks painted without it; colour noise goes altogether.
const GRAIN: (f32, f32) = (0.08, 0.006);
/// A guide keeps its own brightness and colour only within areas of this many
/// halvings (16 pixels). Those of larger areas come from the photo, up to the
/// second (64 pixels) as far as they stand out from the noise.
const AREAS: (usize, usize) = (4, 6);

/// A planar float image with one or three channels.
#[derive(Clone, Debug)]
pub struct Planes {
    pub w: usize,
    pub h: usize,
    pub c: usize,
    pub d: Vec<f32>,
}

/// Where a photo comes from, which decides what its noise looks like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    /// Developed from sensor data by Lumen: noise shaped by demosaicing alone.
    Raw,
    /// A finished picture, e.g. a camera JPEG, with noise already processed.
    Finished,
    /// Plain white noise with this standard deviation (0 to 1), for tests.
    White(f32),
}

/// What all steps need to know. Tells the caller how far the work is, and the
/// work whether to go on.
struct Job<'a> {
    source: Source,
    /// Where the noise of each channel of a RAW starts to vanish.
    white: Vec<f32>,
    report: &'a (dyn Fn(f32) -> bool + Sync),
    stopped: AtomicBool,
}

impl Job<'_> {
    /// `f` of the tiles of this scale are done. Each scale has a quarter of
    /// the pixels of the one before.
    fn done(&self, scale: u32, f: f32) {
        let (before, share) = [(0., 0.76), (0.76, 0.19), (0.95, 0.05)][scale as usize];
        if !(self.report)(before + f * share) {
            self.stopped.store(true, Relaxed);
        }
    }
    fn stopped(&self) -> bool {
        self.stopped.load(Relaxed)
    }
}

/// Remove the noise from an image with values from 0 to 1. `guide` is the same
/// image as another method cleaned it, if there is one. `report` is called with
/// 0 to 1 from worker threads. Once it returns false, the work stops and there
/// is no result.
pub fn denoise(
    mut z: Planes,
    mut guide: Option<Planes>,
    source: Source,
    report: &(dyn Fn(f32) -> bool + Sync),
) -> Option<Planes> {
    assert!((z.c == 1 || z.c == 3) && z.d.len() == z.w * z.h * z.c, "invalid image");
    assert!(guide.as_ref().is_none_or(|g| (g.w, g.h, g.c, g.d.len()) == (z.w, z.h, z.c, z.d.len())), "invalid guide");
    if z.w.min(z.h) < 2 * P {
        return Some(z);
    }
    let curves = (source == Source::Raw).then(|| Curves::measure(&z));
    for image in [Some(&mut z), guide.as_mut()].into_iter().flatten() {
        if let Some(c) = &curves {
            c.forward(image);
        }
        if image.c == 3 {
            opponent(&mut image.d, false);
        }
    }
    let white = curves.as_ref().map(Curves::white).unwrap_or_default();
    let level = match source {
        Source::White(s) => flat(&vec![s; z.c]),
        Source::Raw => spectra(&z, &white, None, 0),
        Source::Finished => flat(&floor(levels(&z))),
    };
    let level = least(level);
    if let Some(guide) = &mut guide {
        take_areas(guide, &z, &level);
    }
    let job = Job { source, white, report, stopped: AtomicBool::new(false) };
    let mut x = at_scale(&z, guide.as_ref(), &level, 0, &job);
    drop(guide);
    if job.stopped() {
        return None;
    }
    if !matches!(source, Source::White(_)) {
        let light = z.w * z.h;
        let grain = GRAIN.0.min(GRAIN.1 / overall(&level[0]));
        x.d[..light].par_iter_mut().zip(&z.d).for_each(|(x, z)| *x += grain * (z - *x));
    }
    drop(z);
    if x.c == 3 {
        opponent(&mut x.d, true);
    }
    if let Some(c) = &curves {
        c.backward(&mut x);
    }
    Some(x)
}

/// [`denoise`] for interleaved 16-bit RGB.
pub fn denoise_rgb16(
    w: usize,
    h: usize,
    rgb: &[u16],
    guide: Option<&[u16]>,
    source: Source,
    report: &(dyn Fn(f32) -> bool + Sync),
) -> Option<Vec<u16>> {
    let n = w * h;
    assert_eq!(rgb.len(), n * 3, "invalid image");
    let planes = |rgb: &[u16]| {
        let mut d = vec![0f32; n * 3];
        d.par_chunks_mut(n.max(1)).enumerate().for_each(|(c, p)| {
            for (v, s) in p.iter_mut().zip(rgb.as_chunks::<3>().0) {
                *v = f32::from(s[c]) / 65535.;
            }
        });
        Planes { w, h, c: 3, d }
    };
    let x = denoise(planes(rgb), guide.map(planes), source, report)?;
    let mut out = vec![0u16; n * 3];
    out.par_chunks_mut(3).enumerate().for_each(|(i, o)| {
        for (c, v) in o.iter_mut().enumerate() {
            let y = x.d[c * n + i];
            // A value that is not a number would have no meaning; keep the photo's.
            *v = if y.is_finite() { (y * 65535. + 0.5).clamp(0., 65535.) as u16 } else { rgb[i * 3 + c] };
        }
    });
    Some(out)
}

fn flat(level: &[f32]) -> Vec<Noise> {
    level.iter().map(|v| [*v; PP]).collect()
}

fn least(mut level: Vec<Noise>) -> Vec<Noise> {
    level.iter_mut().flatten().for_each(|v| *v = v.max(LEAST));
    level
}

/// The level of a channel as a whole.
fn overall(level: &Noise) -> f32 {
    (level.iter().map(|v| v * v).sum::<f32>() / PP as f32).sqrt()
}

fn at_scale(z: &Planes, guide: Option<&Planes>, level: &[Noise], scale: u32, job: &Job) -> Planes {
    if scale == 0
        && job.source == Source::Raw
        && z.c == 3
        && overall(&level[1]) > COARSE_COLOUR
        && z.w.min(z.h) >= 128
    {
        return coarse_colour(z, guide, level, job);
    }
    let mut x = tiled(z, guide, level, scale, job);
    if scale + 1 < SCALES && z.w.min(z.h) >= 128 {
        let s = half(z);
        let below = match job.source {
            Source::White(v) => flat(&vec![v * 0.5f32.powi(scale as i32 + 1); z.c]),
            Source::Raw => spectra(&s, &job.white, Some(level), scale as usize + 1),
            // One level for all coefficients, so any of them tells it.
            Source::Finished => flat(
                &floor(levels(&s))
                    .iter()
                    .zip(level)
                    .map(|(new, v)| new.clamp(0.5 * v[0], 0.6 * v[0]))
                    .collect::<Vec<_>>(),
            ),
        };
        let coarse = at_scale(&s, guide.map(half).as_ref(), &least(below), scale + 1, job);
        drop(s);
        merge(&mut x, coarse);
    }
    x
}

/// Give `guide` the average brightness and colour that larger areas have in the
/// photo: networks tend to shift them. The photo's averages hold noise as well,
/// which would come back as blotches, so a difference counts only as far as it
/// exceeds that.
fn take_areas(guide: &mut Planes, z: &Planes, level: &[Noise]) {
    let off = Planes { d: z.d.iter().zip(&guide.d).map(|(a, b)| a - b).collect(), ..*z };
    let mut sizes = vec![off];
    while sizes.len() <= AREAS.1 && sizes[sizes.len() - 1].w.min(sizes[sizes.len() - 1].h) >= 4 {
        sizes.push(half(&sizes[sizes.len() - 1]));
    }
    let Some(mut low) = sizes.pop() else { return };
    while let Some(up) = sizes.pop() {
        let mut wide = Planes { d: vec![0.; up.d.len()], ..up };
        add_double(&mut wide, &low);
        if sizes.len() >= AREAS.0 {
            for (c, wide) in wide.d.chunks_exact_mut(up.w * up.h).enumerate() {
                let noise = (level[c][0] / (1u32 << sizes.len()) as f32).powi(2);
                add_clear(wide, &up.d[c * up.w * up.h..], up.w, noise);
            }
        }
        low = wide;
    }
    guide.d.par_iter_mut().zip(&low.d).for_each(|(a, b)| *a += b);
}

/// Move a plane towards `to` where the two differ by more than noise of this
/// energy does, judged over 3x3 values.
fn add_clear(x: &mut [f32], to: &[f32], w: usize, noise: f32) {
    let h = x.len() / w;
    let off: Vec<f32> = to.iter().zip(&*x).map(|(a, b)| a - b).collect();
    let near = |v: usize, n: usize| v.saturating_sub(1)..(v + 2).min(n);
    for (i, v) in x.iter_mut().enumerate() {
        let (mut energy, mut count) = (0f32, 0f32);
        for y in near(i / w, h) {
            for o in &off[y * w..][near(i % w, w)] {
                energy += o * o;
                count += 1.;
            }
        }
        *v += off[i] * (1. - noise * count / energy.max(1e-12)).max(0.);
    }
}

/// Bring the smooth part of a result at half the size into `x`.
fn merge(x: &mut Planes, mut coarse: Planes) {
    for (a, b) in coarse.d.iter_mut().zip(&half(x).d) {
        *a -= b;
    }
    let mut low = Planes { d: vec![0.; coarse.d.len()], ..coarse };
    add_double(&mut low, &half(&coarse));
    add_double(x, &low);
}

/// Under heavy noise the finest colour detail is lost anyway: colour is then
/// filtered from half size on, which is both cleaner and twice as fast.
fn coarse_colour(z: &Planes, guide: Option<&Planes>, level: &[Noise], job: &Job) -> Planes {
    let (w, h, n) = (z.w, z.h, z.w * z.h);
    let light = |z: &Planes| Planes { w, h, c: 1, d: z.d[..n].to_vec() };
    let mut x = tiled(&light(z), guide.map(light).as_ref(), &level[..1], 0, job);
    let s = half(z);
    let below = least(spectra(&s, &job.white, Some(level), 1));
    let mut coarse = at_scale(&s, guide.map(half).as_ref(), &below, 1, job);
    drop(s);
    let colour = Planes { c: 2, d: coarse.d.split_off(coarse.w * coarse.h), ..coarse };
    coarse.c = 1;
    merge(&mut x, coarse);
    let mut wide = Planes { w, h, c: 2, d: vec![0.; 2 * n] };
    add_double(&mut wide, &colour);
    x.d.append(&mut wide.d);
    x.c = 3;
    x
}

fn tiled(z: &Planes, guide: Option<&Planes>, level: &[Noise], scale: u32, job: &Job) -> Planes {
    let (w, h, c) = (z.w, z.h, z.c);
    let n = w * h;
    let cuts = |n: usize| -> Vec<(usize, usize)> {
        let k = n.div_ceil(TILE);
        (0..k).map(|i| (i * n / k, (i + 1) * n / k)).collect()
    };
    let columns = cuts(w);
    let jobs: Vec<_> = cuts(h).into_iter().flat_map(|y| columns.iter().map(move |&x| (x, y))).collect();
    // How much a tile over a..b counts at `v`: neighbours cross-fade around their common edge.
    let share = |v: usize, (a, b): (usize, usize), n: usize| {
        let f = |d: isize| ((d as f32 + 0.5) / (2 * FADE) as f32 + 0.5).clamp(0., 1.);
        let left = if a == 0 { 1. } else { f(v as isize - a as isize) };
        let right = if b == n { 1. } else { f(b as isize - 1 - v as isize) };
        left * right
    };
    let out = Mutex::new(vec![0f32; n * c]);
    let finished = AtomicUsize::new(0);
    jobs.par_iter().for_each(|&(tx, ty)| {
        if job.stopped() {
            return;
        }
        let (x0, x1) = (tx.0.saturating_sub(PAD), (tx.1 + PAD).min(w));
        let (y0, y1) = (ty.0.saturating_sub(PAD), (ty.1 + PAD).min(h));
        let cut = |z: &Planes| {
            let mut t = Planes { w: x1 - x0, h: y1 - y0, c, d: Vec::with_capacity((x1 - x0) * (y1 - y0) * c) };
            for cc in 0..c {
                for y in y0..y1 {
                    t.d.extend_from_slice(&z.d[cc * n + y * w + x0..cc * n + y * w + x1]);
                }
            }
            t
        };
        let t = tile(&cut(z), guide.map(cut).as_ref(), level);
        let fx: Vec<f32> = (x0..x1).map(|x| share(x, tx, w)).collect();
        let mut out = out.lock().unwrap_or_else(|p| p.into_inner());
        for (cc, plane) in t.d.chunks_exact(t.w * t.h).enumerate() {
            for (y, row) in (y0..y1).zip(plane.chunks_exact(t.w)) {
                let fy = share(y, ty, h);
                if fy > 0. {
                    let at = cc * n + y * w + x0;
                    for ((o, v), f) in out[at..at + t.w].iter_mut().zip(row).zip(&fx) {
                        *o += v * f * fy;
                    }
                }
            }
        }
        drop(out);
        job.done(scale, (finished.fetch_add(1, Relaxed) + 1) as f32 / jobs.len() as f32);
    });
    Planes { w, h, c, d: out.into_inner().unwrap_or_else(|p| p.into_inner()) }
}

/// Orthonormal brightness and colour axes, which keep white noise white.
fn opponent(d: &mut [f32], inverse: bool) {
    let n = d.len() / 3;
    let (a, b, c) = (1. / 3f32.sqrt(), 1. / 2f32.sqrt(), 1. / 6f32.sqrt());
    let (r, rest) = d.split_at_mut(n);
    let (g, bl) = rest.split_at_mut(n);
    let rows = 1 << 16;
    r.par_chunks_mut(rows).zip(g.par_chunks_mut(rows)).zip(bl.par_chunks_mut(rows)).for_each(|((r, g), bl)| {
        for ((r, g), bl) in r.iter_mut().zip(g).zip(bl) {
            let (x, y, z) = (*r, *g, *bl);
            (*r, *g, *bl) = if inverse {
                (a * x + b * y + c * z, a * x - 2. * c * z, a * x - b * y + c * z)
            } else {
                (a * (x + y + z), b * (x - z), c * (x - 2. * y + z))
            };
        }
    });
}

fn half(g: &Planes) -> Planes {
    let (w, h, n) = (g.w / 2, g.h / 2, g.w * g.h);
    let mut d = vec![0f32; w * h * g.c];
    d.par_chunks_mut(w).enumerate().for_each(|(r, row)| {
        let (c, y) = (r / h, r % h);
        let (a, b) = (&g.d[c * n + 2 * y * g.w..], &g.d[c * n + (2 * y + 1) * g.w..]);
        for (x, o) in row.iter_mut().enumerate() {
            *o = 0.25 * (a[2 * x] + a[2 * x + 1] + b[2 * x] + b[2 * x + 1]);
        }
    });
    Planes { w, h, c: g.c, d }
}

/// Add the smooth (bilinear) enlargement of `s` to `g`.
fn add_double(g: &mut Planes, s: &Planes) {
    let (h, m) = (g.h, s.w * s.h);
    let at = |v: usize, k: usize| {
        let u = ((v as f32 - 0.5) * 0.5).clamp(0., (k - 1) as f32);
        let i = (u as usize).min(k.saturating_sub(2));
        (i, u - i as f32)
    };
    let columns: Vec<_> = (0..g.w).map(|x| at(x, s.w)).collect();
    g.d.par_chunks_mut(g.w).enumerate().for_each(|(r, row)| {
        let (c, y) = (r / h, r % h);
        let (yi, fy) = at(y, s.h);
        let (a, b) = (&s.d[c * m + yi * s.w..], &s.d[c * m + (yi + 1) * s.w..]);
        for (o, &(i, fx)) in row.iter_mut().zip(&columns) {
            let (top, bottom) = (a[i] + fx * (a[i + 1] - a[i]), b[i] + fx * (b[i + 1] - b[i]));
            *o += top + fy * (bottom - top);
        }
    });
}

#[cfg(test)]
mod tests;
