//! What the noise of one photo looks like, measured from the photo itself.

use crate::{P, PP, Planes, filter::dct_matrix};
use rayon::prelude::*;

/// Demosaicing turns white sensor noise into noise whose coarse waves are this
/// much stronger than its fine ones, for brightness and the two colour axes.
const DEMOSAIC: [f32; 3] = [1.7, 3.3, 4.2];
/// The quietest patches of a photo hold a little less noise than the rest.
const RAW_GAIN: f32 = 1.3;
/// Patches looked at, at most, per channel.
const SAMPLES: f64 = 200_000.;
const STEPS: usize = 256;
/// Energy of a patch that is as good as flat in an 8-bit picture.
const WIPED: f32 = 40.0 / (255. * 255.);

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

/// Noise level of every channel (brightness, then the colour axes).
pub(crate) fn levels(g: &Planes, raw: bool) -> Vec<f32> {
    let (w, n) = (g.w, g.w * g.h);
    // The brightness axis is longer than a single channel by this much.
    let full = (g.c as f32).sqrt();
    (0..g.c)
        .map(|c| {
            let all = patches(g, c, |x, y, _, e| {
                let mut parity = [0f32; 2];
                for (i, v) in e.iter().enumerate().skip(1) {
                    parity[(i / P + i % P) & 1] += v;
                }
                let light = (0..P).map(|i| g.d[(y + i) * w + x..][..P].iter().sum::<f32>()).sum::<f32>();
                let light = light / (PP as f32 * full);
                (light > 0.08 && light < 0.92, Patch { parity, e: *e })
            });
            debug_assert!(n > 0);
            // Crushed blacks and blown highlights hide their noise.
            let clear: Vec<&Patch> = all.iter().filter(|v| v.0).map(|v| &v.1).collect();
            let s = if clear.len() * 10 > all.len() { clear } else { all.iter().map(|v| &v.1).collect() };
            // JPEG wipes the weakest noise out of whole blocks. Those say nothing
            // about the noise in the rest of the photo.
            let live: Vec<&Patch> = s.iter().copied().filter(|v| v.parity[0] + v.parity[1] > WIPED).collect();
            let s = if !raw && live.len() * 4 > 3 * s.len() { live } else { s };
            let e = quiet(&s);
            let low = ((e[1] + e[P] + e[P + 1]) / 3.).sqrt().max(2e-5);
            let fine: Vec<f32> = (0..PP).filter(|i| i / P + i % P >= P).map(|i| e[i]).collect();
            let high = (fine.iter().sum::<f32>() / fine.len() as f32).sqrt().max(2e-5);
            if raw && g.c == 3 {
                // The photo itself has little fine detail in quiet patches, so
                // the fine noise is known best and the coarse follows from it.
                return high * DEMOSAIC[c] * RAW_GAIN;
            }
            // Processed noise is strongest in its coarse part, and that is what
            // remains visible. If fine and coarse are alike, the noise is white
            // and the fine part measures it best.
            let white = ((high / low - 0.35) / 0.25).clamp(0., 1.);
            low * (high / low).powf(white)
        })
        .collect()
}

/// Colour noise is not taken to be weaker than brightness noise.
pub(crate) fn floor(mut level: Vec<f32>) -> Vec<f32> {
    let y = level[0];
    level.iter_mut().for_each(|v| *v = v.max(y));
    level
}

/// Energy of every coefficient in the flattest patches. A coefficient of one
/// parity is measured where the *other* parity is quiet, so picking quiet
/// patches does not itself make the noise look weaker.
fn quiet(s: &[&Patch]) -> [f32; PP] {
    let mut out = [0f32; PP];
    let n = (s.len() / 100).max(100).min(s.len());
    for parity in 0..2 {
        let mut order: Vec<&Patch> = s.to_vec();
        if n < order.len() {
            order.select_nth_unstable_by(n, |a, b| a.parity[1 - parity].total_cmp(&b.parity[1 - parity]));
        }
        for patch in &order[..n] {
            for i in (1..PP).filter(|i| (i / P + i % P) & 1 == parity) {
                out[i] += patch.e[i] / n as f32;
            }
        }
    }
    out
}
