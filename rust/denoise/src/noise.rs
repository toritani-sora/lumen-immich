//! What the noise of one photo looks like, measured from the photo itself.

use crate::{Noise, P, PP, Planes, filter::dct_matrix, opponent};
use rayon::prelude::*;

/// Demosaicing turns white sensor noise into noise whose coarse waves are much
/// stronger than its fine ones. This is the strength at each DCT coefficient
/// (the upper triangle, row by row) in units of the fine half, at full, half and
/// quarter size, for brightness and the two colour axes. It was measured on
/// developed RAWs of grey fields.
const DEMOSAIC: [[[f32; P * (P + 1) / 2]; 3]; 3] = [
    [
        [2.97, 2.48, 2.20, 1.88, 1.53, 1.25, 2.25, 2.04, 1.76, 1.42, 1.13, 1.86, 1.61, 1.29, 1.00, 1.38, 1.08, 0.81, 0.82, 0.58, 0.41],
        [9.20, 7.55, 5.87, 4.04, 2.38, 1.22, 6.14, 4.74, 3.25, 1.94, 1.02, 3.62, 2.45, 1.48, 0.85, 1.65, 1.01, 0.68, 0.70, 0.57, 0.53],
        [11.10, 9.00, 6.72, 4.23, 2.29, 1.15, 7.27, 5.42, 3.41, 1.87, 0.96, 4.04, 2.57, 1.45, 0.83, 1.68, 1.04, 0.70, 0.74, 0.61, 0.58],
    ],
    [
        [1.75, 1.47, 1.38, 1.27, 1.17, 1.09, 1.39, 1.32, 1.22, 1.12, 1.06, 1.25, 1.16, 1.07, 1.02, 1.09, 1.01, 0.96, 0.95, 0.91, 0.87],
        [2.64, 2.38, 2.14, 1.82, 1.50, 1.26, 2.18, 1.97, 1.67, 1.37, 1.16, 1.77, 1.49, 1.23, 1.03, 1.25, 1.03, 0.86, 0.84, 0.69, 0.57],
        [2.92, 2.62, 2.35, 1.97, 1.56, 1.22, 2.40, 2.15, 1.80, 1.43, 1.12, 1.93, 1.61, 1.27, 1.00, 1.34, 1.06, 0.83, 0.84, 0.66, 0.52],
    ],
    [
        [1.48, 1.23, 1.20, 1.14, 1.10, 1.06, 1.20, 1.17, 1.13, 1.07, 1.04, 1.13, 1.10, 1.04, 1.01, 1.04, 1.01, 0.98, 0.97, 0.94, 0.91],
        [1.55, 1.45, 1.37, 1.28, 1.19, 1.11, 1.38, 1.33, 1.23, 1.15, 1.07, 1.26, 1.19, 1.09, 1.02, 1.11, 1.02, 0.95, 0.94, 0.88, 0.83],
        [1.54, 1.44, 1.38, 1.28, 1.19, 1.11, 1.39, 1.33, 1.24, 1.15, 1.07, 1.27, 1.19, 1.09, 1.02, 1.11, 1.02, 0.95, 0.94, 0.88, 0.81],
    ],
];
/// The quietest patches of a photo hold a little less noise than the rest.
const RAW_GAIN: f32 = 1.2;
/// In brightness at full size this grows by the last value, from the first to the
/// second strength of the fine noise: strong noise differs more between areas,
/// and what is left of it looks like brush strokes.
const RAW_MORE: (f32, f32, f32) = (0.02, 0.06, 0.2);
/// How far the noise at one coefficient may exceed what demosaicing makes of the
/// fine noise. Noise alone has energies of a known spread, a tail of 3. If the
/// flattest patches show that, they are free of structure and other processing
/// may have made the noise coarser. Beyond a tail of 4 the excess is the photo's
/// own structure.
const EXCESS: (f32, f32) = (1.15, 2.);
const TAIL: (f32, f32) = (3.4, 4.);
/// Noise is as strong across as it is along. Wood grain, say, is not: the energy
/// of a coefficient counts only up to this multiple of its mirror image's.
const ALIKE: f32 = 1.1;
/// The fine half at half the size, at most, in units of the third coefficient
/// (diagonally) above it. The same waves are half as strong there.
const HALVED: f32 = 0.57;
/// Patches looked at, at most, per channel.
const SAMPLES: f64 = 200_000.;
const STEPS: usize = 256;
/// Energy of a patch that is as good as flat in an 8-bit picture.
const WIPED: f32 = 40.0 / (255. * 255.);
/// Above this value a developed RAW is close to white. The tone curve and
/// clipping squeeze the noise there, so the curves can't make up for it.
const WHITE: f32 = 0.93;

fn spacing(g: &Planes) -> usize {
    (((g.w * g.h) as f64 / SAMPLES).sqrt().ceil() as usize).max(2)
}

/// Mean and squared DCT coefficients of the patches of channel `c`.
fn patches<T: Send>(g: &Planes, c: usize, f: impl Fn(usize, usize, f32, &[f32; PP]) -> T + Sync) -> Vec<T> {
    let (w, h, st, m) = (g.w, g.h, spacing(g), dct_matrix());
    let d = &g.d[c * w * h..(c + 1) * w * h];
    (0..=(h - P) / st)
        .into_par_iter()
        .flat_map_iter(|v| {
            let y = v * st;
            let (m, f) = (&m, &f);
            (0..=w - P).step_by(st).map(move |x| {
                let mut t = [0f32; PP];
                let mut e = [0f32; PP];
                for i in 0..P {
                    let row = &d[(y + i) * w + x..][..P];
                    for q in 0..P {
                        t[i * P + q] = (0..P).map(|j| row[j] * m[q * P + j]).sum();
                    }
                }
                for q in 0..P {
                    for j in 0..P {
                        e[q * P + j] = (0..P).map(|i| t[i * P + j] * m[q * P + i]).sum();
                    }
                }
                let mean = e[0] / P as f32;
                e.iter_mut().for_each(|v| *v *= *v);
                f(x, y, mean, &e)
            })
        })
        .collect()
}

/// Curves, one per channel, under which the noise is equally strong at every
/// brightness. Sensor noise, white balance and tone all change its strength.
pub(crate) struct Curves {
    t: Vec<Vec<f32>>,
    lo: f32,
    hi: f32,
}

impl Curves {
    pub fn measure(g: &Planes) -> Curves {
        let lo = g.d.par_iter().copied().reduce(|| f32::MAX, f32::min);
        let hi = g.d.par_iter().copied().reduce(|| f32::MIN, f32::max).max(lo + 1e-4);
        let t = (0..g.c).map(|c| Self::channel(g, c, lo, hi)).collect();
        Curves { t, lo, hi }
    }

    fn channel(g: &Planes, c: usize, lo: f32, hi: f32) -> Vec<f32> {
        // Mean, energy of the coarse and energy of the fine coefficients.
        let mut s = patches(g, c, |_, _, mean, e| {
            let (mut coarse, mut fine) = (0f32, 0f32);
            for (i, v) in e.iter().enumerate().skip(1) {
                *(if i / P + i % P >= P { &mut fine } else { &mut coarse }) += v;
            }
            (mean, coarse, fine)
        });
        s.par_sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let bins = (s.len() / 1000).clamp(4, 24).min(s.len());
        let per = s.len() / bins;
        // In each band of brightness: the fine noise of the patches with the least coarse structure.
        let points: Vec<(f32, f32)> = s
            .chunks_exact_mut(per)
            .take(bins)
            .map(|r| {
                let mean = r[per / 2].0;
                let k = (per / 10).max(40).min(per);
                if k < per {
                    r.select_nth_unstable_by(k, |a, b| a.1.total_cmp(&b.1));
                }
                (mean, (r[..k].iter().map(|v| v.2).sum::<f32>() / k as f32).sqrt())
            })
            .collect();
        let y: Vec<f32> = (0..bins)
            .map(|i| {
                let mut v: Vec<f32> = points[i.saturating_sub(1)..(i + 2).min(bins)].iter().map(|x| x.1).collect();
                v.sort_by(f32::total_cmp);
                0.5 * (v[(v.len() - 1) / 2] + v[v.len() / 2])
            })
            .collect();
        let top = y.iter().copied().fold(0f32, f32::max).max(1e-7);
        let mean = y.iter().sum::<f32>() / bins as f32 + 1e-9;
        let at = |v: f32| {
            let i = points.partition_point(|t| t.0 < v);
            let r = if i == 0 || i == bins {
                y[i.min(bins - 1)]
            } else {
                let (a, b) = (points[i - 1].0, points[i].0);
                y[i - 1] + (v - a) / (b - a).max(1e-9) * (y[i] - y[i - 1])
            };
            // Clipped black and white look noiseless, but are not.
            r.max(top * 0.2)
        };
        let dx = (hi - lo) / STEPS as f32;
        let mut sum = 0f32;
        let mut out = vec![0f32];
        for i in 0..STEPS {
            sum += dx * mean / at(lo + (i as f32 + 0.5) * dx);
            out.push(sum);
        }
        out
    }

    pub fn forward(&self, g: &mut Planes) {
        let k = STEPS as f32 / (self.hi - self.lo);
        for (t, plane) in self.t.iter().zip(g.d.chunks_exact_mut(g.w * g.h)) {
            plane.par_iter_mut().for_each(|v| {
                let x = (*v - self.lo) * k;
                let i = (x.max(0.) as usize).min(STEPS - 1);
                *v = t[i] + (x - i as f32) * (t[i + 1] - t[i]);
            });
        }
    }

    /// What [`WHITE`] becomes in every channel.
    pub fn white(&self) -> Vec<f32> {
        let c = self.t.len();
        let mut g = Planes { w: 1, h: 1, c, d: vec![WHITE; c] };
        self.forward(&mut g);
        g.d
    }

    pub fn backward(&self, g: &mut Planes) {
        let k = (self.hi - self.lo) / STEPS as f32;
        for (t, plane) in self.t.iter().zip(g.d.chunks_exact_mut(g.w * g.h)) {
            plane.par_iter_mut().for_each(|v| {
                let i = t.partition_point(|x| x <= v).clamp(1, STEPS) - 1;
                *v = self.lo + k * (i as f32 + (*v - t[i]) / (t[i + 1] - t[i]));
            });
        }
    }
}

struct Patch {
    /// Energy of the coefficients whose indices add up to an even / odd number.
    parity: [f32; 2],
    e: [f32; PP],
}

/// The flattest patches of channel `c`. `white` is where the noise of each
/// channel of a RAW starts to vanish.
fn flattest(g: &Planes, c: usize, white: Option<&[f32]>) -> Quiet {
    let (w, n) = (g.w, g.w * g.h);
    let all = patches(g, c, |x, y, _, e| {
        let mut parity = [0f32; 2];
        for (i, v) in e.iter().enumerate().skip(1) {
            parity[(i / P + i % P) & 1] += v;
        }
        let mut mean = [0f32; 3];
        for (c, mean) in mean[..g.c].iter_mut().enumerate() {
            let rows = (0..P).map(|i| g.d[c * n + (y + i) * w + x..][..P].iter().sum::<f32>());
            *mean = rows.sum::<f32>() / PP as f32;
        }
        if g.c == 3 {
            opponent(&mut mean, true);
        }
        let mean = &mean[..g.c];
        let light = mean.iter().sum::<f32>() / g.c as f32;
        let middle = light > 0.08 && light < 0.92;
        let below = white.map_or(light < 0.92, |white| mean.iter().zip(white).all(|(v, white)| v < white));
        (middle, below, Patch { parity, e: *e })
    });
    // Crushed blacks and blown highlights hide their noise. A bright wall must
    // not decide for the people before it, unless there is hardly anything else.
    // A photo that is nearly all dark, though, is about its dark parts.
    let pick = |f: fn(bool, bool) -> bool| -> Vec<&Patch> { all.iter().filter(|v| f(v.0, v.1)).map(|v| &v.2).collect() };
    let mut s = pick(|middle, below| middle && below);
    if s.len() * 10 <= all.len() {
        s = pick(|_, below| below);
    }
    if s.len() * 25 <= all.len() {
        s = pick(|_, _| true);
    }
    // JPEG wipes the weakest noise out of whole blocks. Those say nothing
    // about the noise in the rest of the photo.
    let live: Vec<&Patch> = s.iter().copied().filter(|v| v.parity[0] + v.parity[1] > WIPED).collect();
    quiet(if white.is_none() && live.len() * 4 > 3 * s.len() { &live } else { &s })
}

/// Strength of the fine half of a spectrum of energies.
fn fine(e: &[f32; PP]) -> f32 {
    let half = (0..PP).filter(|i| i / P + i % P >= P);
    (half.clone().map(|i| e[i]).sum::<f32>() / half.count() as f32).sqrt()
}

/// Noise level of every channel (brightness, then the colour axes) of a
/// finished picture, or of any other whose noise is not known to be a RAW's.
pub(crate) fn levels(g: &Planes) -> Vec<f32> {
    (0..g.c)
        .map(|c| {
            let e = flattest(g, c, None).e;
            let low = ((e[1] + e[P] + e[P + 1]) / 3.).sqrt().max(2e-5);
            let high = fine(&e).max(2e-5);
            // Processed noise is strongest in its coarse part, and that is what
            // remains visible. If fine and coarse are alike, the noise is white
            // and the fine part measures it best.
            let white = ((high / low - 0.35) / 0.25).clamp(0., 1.);
            low * (high / low).powf(white)
        })
        .collect()
}

/// Noise of a developed RAW, coefficient by coefficient. One level for all of
/// them would wipe out fine detail, whose noise is weak, and leave the coarse
/// noise as blotches. `white` comes from [`Curves::white`], `above` is the
/// result at twice the size, `scale` how often the photo has been halved.
pub(crate) fn spectra(g: &Planes, white: &[f32], above: Option<&[Noise]>, scale: usize) -> Vec<Noise> {
    (0..g.c)
        .map(|c| {
            let Quiet { e, tail } = flattest(g, c, Some(white));
            let mut high = fine(&e).max(2e-5);
            if let Some(above) = above {
                high = high.min(HALVED / RAW_GAIN * above[c][2 * P + 2]);
            }
            let most = tail.map(|t| {
                let pure = ((TAIL.1 - t) / (TAIL.1 - TAIL.0)).clamp(0., 1.);
                EXCESS.0 * (EXCESS.1 / EXCESS.0).powf(pure)
            });
            let more = ((high - RAW_MORE.0) / (RAW_MORE.1 - RAW_MORE.0)).clamp(0., 1.);
            let gain = RAW_GAIN + if c == 0 && scale == 0 { RAW_MORE.2 * more } else { 0. };
            std::array::from_fn(|i| {
                let (a, b) = (i / P, i % P);
                let (u, v) = (a.min(b), a.max(b));
                let usual = high * DEMOSAIC[scale][c][u * P - u * (u + 1) / 2 + v];
                // A patch says nothing about the noise of its average.
                let (p, q) = (e[a * P + b], e[b * P + a]);
                let seen = if i == 0 { usual } else { (0.5 * (p + q)).min(ALIKE * p.min(q)).sqrt() };
                gain * seen.clamp(0.3 * usual, most[band(i)] * usual)
            })
        })
        .collect()
}

/// Colour noise is not taken to be weaker than brightness noise.
pub(crate) fn floor(mut level: Vec<f32>) -> Vec<f32> {
    let y = level[0];
    level.iter_mut().for_each(|v| *v = v.max(y));
    level
}

/// The flattest patches of a channel.
struct Quiet {
    /// Mean energy of every coefficient.
    e: [f32; PP],
    /// Mean of the squared energies over the square of the mean, for the
    /// coarse, the middle and the fine coefficients. It is 3 for noise.
    tail: [f32; 3],
}

/// Coarse, middle or fine.
fn band(i: usize) -> usize {
    match i / P + i % P {
        0..=2 => 0,
        3..P => 1,
        _ => 2,
    }
}

/// A coefficient of one parity is measured where the *other* parity is quiet,
/// so picking quiet patches does not itself make the noise look weaker.
fn quiet(s: &[&Patch]) -> Quiet {
    let mut e = [0f32; PP];
    let mut square = [0f32; PP];
    let n = (s.len() / 100).max(100).min(s.len());
    for parity in 0..2 {
        let mut order: Vec<&Patch> = s.to_vec();
        if n < order.len() {
            order.select_nth_unstable_by(n, |a, b| a.parity[1 - parity].total_cmp(&b.parity[1 - parity]));
        }
        for patch in &order[..n] {
            for i in (1..PP).filter(|i| (i / P + i % P) & 1 == parity) {
                e[i] += patch.e[i] / n as f32;
                square[i] += patch.e[i] * patch.e[i] / n as f32;
            }
        }
    }
    let tail = std::array::from_fn(|b| {
        let all = (1..PP).filter(|&i| band(i) == b);
        all.clone().map(|i| square[i] / (e[i] * e[i]).max(1e-30)).sum::<f32>() / all.count() as f32
    });
    Quiet { e, tail }
}
