//! Building blocks of the effects: pictures as 0..1 floats, sampling, blurs,
//! rank filters, noise that is the same on every device, and cell patterns.
use crate::blur::Field;
use rayon::prelude::*;

pub(crate) type Px = [f32; 3];

/// A colour picture. Values are 0..1; effects may leave that range on the way.
#[derive(Clone)]
pub(crate) struct Pic {
    pub w: usize,
    pub h: usize,
    pub px: Vec<Px>,
}

/// One value per pixel: brightness, height or a mask.
#[derive(Clone)]
pub(crate) struct Map {
    pub w: usize,
    pub h: usize,
    pub v: Vec<f32>,
}

pub(crate) fn luma(c: Px) -> f32 {
    c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114
}
pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
pub(crate) fn mix(a: Px, b: Px, t: f32) -> Px {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}
pub(crate) fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
pub(crate) fn unit(c: Px) -> Px {
    c.map(|v| v.clamp(0., 1.))
}
/// The unit vector of an angle in degrees, counted anticlockwise from the
/// right as on paper, in picture coordinates (y runs down).
pub(crate) fn direction(degrees: f32) -> (f32, f32) {
    let (s, c) = degrees.to_radians().sin_cos();
    (c, -s)
}

impl Pic {
    pub fn long(&self) -> f32 {
        self.w.max(self.h) as f32
    }
    /// Every pixel from its position and the colour it has now.
    pub fn map(&self, f: impl Fn(usize, usize, Px) -> Px + Sync) -> Pic {
        let mut out = self.clone();
        out.px
            .par_chunks_mut(self.w)
            .enumerate()
            .for_each(|(y, row)| {
                row.iter_mut()
                    .enumerate()
                    .for_each(|(x, c)| *c = f(x, y, *c))
            });
        out
    }
    /// A picture of the same size, each pixel from its centre.
    pub fn make(&self, f: impl Fn(f32, f32) -> Px + Sync) -> Pic {
        let mut px = vec![[0.; 3]; self.w * self.h];
        px.par_chunks_mut(self.w).enumerate().for_each(|(y, row)| {
            row.iter_mut()
                .enumerate()
                .for_each(|(x, c)| *c = f(x as f32 + 0.5, y as f32 + 0.5))
        });
        Pic {
            w: self.w,
            h: self.h,
            px,
        }
    }
    pub fn gray(&self) -> Map {
        Map {
            w: self.w,
            h: self.h,
            v: self.px.par_iter().map(|c| luma(*c)).collect(),
        }
    }
    pub fn get(&self, x: isize, y: isize) -> Px {
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let y = y.clamp(0, self.h as isize - 1) as usize;
        self.px[y * self.w + x]
    }
    /// The colour at a point, bilinear; the edge continues outside.
    pub fn at(&self, x: f32, y: f32) -> Px {
        let (x, y) = (x - 0.5, y - 0.5);
        let (fx, fy) = (x.floor(), y.floor());
        let (ix, iy) = (fx as isize, fy as isize);
        let (tx, ty) = (x - fx, y - fy);
        let top = mix(self.get(ix, iy), self.get(ix + 1, iy), tx);
        let bottom = mix(self.get(ix, iy + 1), self.get(ix + 1, iy + 1), tx);
        mix(top, bottom, ty)
    }
    /// The colour at a point, bicubic, for bent pictures.
    pub fn fine(&self, x: f32, y: f32) -> Px {
        let (x, y) = (x - 0.5, y - 0.5);
        let (fx, fy) = (x.floor(), y.floor());
        let weights = |t: f32| {
            let (t2, t3) = (t * t, t * t * t);
            [
                -0.5 * t + t2 - 0.5 * t3,
                1. - 2.5 * t2 + 1.5 * t3,
                0.5 * t + 2. * t2 - 1.5 * t3,
                -0.5 * t2 + 0.5 * t3,
            ]
        };
        let (kx, ky) = (weights(x - fx), weights(y - fy));
        let mut out = [0.; 3];
        for (j, wy) in ky.iter().enumerate() {
            for (i, wx) in kx.iter().enumerate() {
                let c = self.get(fx as isize + i as isize - 1, fy as isize + j as isize - 1);
                for k in 0..3 {
                    out[k] += c[k] * wx * wy;
                }
            }
        }
        out.map(|v| v.max(0.))
    }
    /// Move every pixel: `f` gives the point that is shown at (x, y).
    pub fn warp(&self, f: impl Fn(f32, f32) -> (f32, f32) + Sync) -> Pic {
        self.make(|x, y| {
            let (u, v) = f(x, y);
            if u == x && v == y {
                self.at(x, y)
            } else {
                self.fine(u, v)
            }
        })
    }
    pub fn blur(&self, sigma: f32) -> Pic {
        if sigma < 0.05 {
            return self.clone();
        }
        let field = Field::new(self.w, self.h, sigma.max(0.4), |i| self.px[i]);
        let mut out = self.clone();
        // Below 0.4 the kernel would be a single pixel: mix it in instead.
        let t = (sigma / 0.4).min(1.);
        out.px.par_iter_mut().enumerate().for_each(|(i, c)| {
            let b = field.sample(i);
            *c = if t < 1. { mix(*c, b, t) } else { b };
        });
        out
    }
    pub fn mean(&self) -> Px {
        let sum = self
            .px
            .par_iter()
            .map(|c| c.map(f64::from))
            .reduce(|| [0f64; 3], |a, b| [a[0] + b[0], a[1] + b[1], a[2] + b[2]]);
        sum.map(|s| (s / self.px.len().max(1) as f64) as f32)
    }
    /// The colour between the darkest and the lightest, by share of the pixels.
    pub fn spread(&self) -> [Vec<u32>; 3] {
        let mut out = [vec![0u32; 1024], vec![0u32; 1024], vec![0u32; 1024]];
        for c in &self.px {
            for k in 0..3 {
                out[k][(c[k].clamp(0., 1.) * 1023.) as usize] += 1;
            }
        }
        out
    }
}

impl Map {
    pub fn map(&self, f: impl Fn(f32) -> f32 + Sync) -> Map {
        Map {
            w: self.w,
            h: self.h,
            v: self.v.par_iter().map(|v| f(*v)).collect(),
        }
    }
    pub fn make(&self, f: impl Fn(f32, f32) -> f32 + Sync) -> Map {
        let mut v = vec![0.; self.w * self.h];
        v.par_chunks_mut(self.w).enumerate().for_each(|(y, row)| {
            row.iter_mut()
                .enumerate()
                .for_each(|(x, c)| *c = f(x as f32 + 0.5, y as f32 + 0.5))
        });
        Map {
            w: self.w,
            h: self.h,
            v,
        }
    }
    pub fn get(&self, x: isize, y: isize) -> f32 {
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let y = y.clamp(0, self.h as isize - 1) as usize;
        self.v[y * self.w + x]
    }
    pub fn at(&self, x: f32, y: f32) -> f32 {
        let (x, y) = (x - 0.5, y - 0.5);
        let (fx, fy) = (x.floor(), y.floor());
        let (ix, iy) = (fx as isize, fy as isize);
        let (tx, ty) = (x - fx, y - fy);
        let top = lerp(self.get(ix, iy), self.get(ix + 1, iy), tx);
        let bottom = lerp(self.get(ix, iy + 1), self.get(ix + 1, iy + 1), tx);
        lerp(top, bottom, ty)
    }
    pub fn blur(&self, sigma: f32) -> Map {
        if sigma < 0.05 {
            return self.clone();
        }
        let field = Field::new(self.w, self.h, sigma.max(0.4), |i| [self.v[i]]);
        let t = (sigma / 0.4).min(1.);
        let v = (0..self.v.len())
            .into_par_iter()
            .map(|i| lerp(self.v[i], field.sample(i)[0], t))
            .collect();
        Map {
            w: self.w,
            h: self.h,
            v,
        }
    }
    /// The slope at a pixel (Sobel), per pixel.
    pub fn slope(&self, x: usize, y: usize) -> (f32, f32) {
        let (x, y) = (x as isize, y as isize);
        let g = |i: isize, j: isize| self.get(x + i, y + j);
        let dx = g(1, -1) + 2. * g(1, 0) + g(1, 1) - g(-1, -1) - 2. * g(-1, 0) - g(-1, 1);
        let dy = g(-1, 1) + 2. * g(0, 1) + g(1, 1) - g(-1, -1) - 2. * g(0, -1) - g(1, -1);
        (dx / 8., dy / 8.)
    }
    /// How strong the edges are, about 0..1 at width `sigma`.
    pub fn edges(&self, sigma: f32) -> Map {
        let soft = self.blur(sigma);
        let gain = 2.5 * sigma.max(0.8);
        let mut out = self.clone();
        out.v
            .par_chunks_mut(self.w)
            .enumerate()
            .for_each(|(y, row)| {
                row.iter_mut().enumerate().for_each(|(x, v)| {
                    let (dx, dy) = soft.slope(x, y);
                    *v = (dx.hypot(dy) * gain).min(1.);
                })
            });
        out
    }
    /// The surface lit from `angle`: about -1 (in shadow) to 1 (facing the light).
    pub fn relief(&self, angle: f32, depth: f32) -> Map {
        let (lx, ly) = direction(angle);
        let mut out = self.clone();
        out.v
            .par_chunks_mut(self.w)
            .enumerate()
            .for_each(|(y, row)| {
                row.iter_mut().enumerate().for_each(|(x, v)| {
                    let (dx, dy) = self.slope(x, y);
                    // A slope that rises away from the light faces it.
                    let s = -(dx * lx + dy * ly) * depth;
                    *v = s / (1. + s * s).sqrt();
                })
            });
        out
    }
}

/// Means over a square of `r` pixels to each side, at a cost that does not
/// depend on `r`.
pub(crate) fn box_blur<const N: usize>(
    w: usize,
    h: usize,
    src: &[[f32; N]],
    r: usize,
) -> Vec<[f32; N]> {
    let pass = |src: &[[f32; N]], w: usize, h: usize| {
        // Rows are averaged and written as columns, so the second pass turns
        // the picture back.
        let mut rows = vec![[0f32; N]; w * h];
        rows.par_chunks_mut(w)
            .zip(src.par_chunks(w))
            .for_each(|(out, row)| {
                let mut sum = [0f64; N];
                for px in &row[..=r.min(w - 1)] {
                    for (sum, v) in sum.iter_mut().zip(px) {
                        *sum += f64::from(*v);
                    }
                }
                for x in 0..w {
                    let (from, to) = (x.saturating_sub(r), (x + r).min(w - 1));
                    let n = (to - from + 1) as f64;
                    out[x] = std::array::from_fn(|k| (sum[k] / n) as f32);
                    if x + r + 1 < w {
                        for k in 0..N {
                            sum[k] += f64::from(row[x + r + 1][k]);
                        }
                    }
                    if x >= r {
                        for k in 0..N {
                            sum[k] -= f64::from(row[x - r][k]);
                        }
                    }
                }
            });
        let mut out = vec![[0f32; N]; w * h];
        out.par_chunks_mut(h).enumerate().for_each(|(x, col)| {
            for (y, v) in col.iter_mut().enumerate() {
                *v = rows[y * w + x];
            }
        });
        out
    };
    let turned = pass(src, w, h);
    pass(&turned, h, w)
}

/// The middle value of the pixels around each one, per channel.
pub(crate) fn median(p: &Pic, radius: f32) -> Pic {
    const FINE: usize = 1024;
    const COARSE: usize = 32;
    let r = radius.round().max(1.) as isize;
    // A disc, as half widths by row.
    let spans: Vec<isize> = (-r..=r)
        .map(|d| ((radius + 0.35).powi(2) - (d * d) as f32).max(0.).sqrt() as isize)
        .collect();
    let bins: Vec<[u16; 3]> =
        p.px.par_iter()
            .map(|c| c.map(|v| (v.clamp(0., 1.) * (FINE - 1) as f32).round() as u16))
            .collect();
    let (w, h) = (p.w as isize, p.h as isize);
    let total: isize = spans.iter().map(|s| 2 * s + 1).sum();
    let mut out = p.clone();
    out.px.par_chunks_mut(p.w).enumerate().for_each(|(y, row)| {
        let y = y as isize;
        let mut fine = vec![[0i32; 3]; FINE];
        let mut coarse = vec![[0i32; 3]; COARSE];
        let put = |x: isize, v: isize, d: i32, fine: &mut [[i32; 3]], coarse: &mut [[i32; 3]]| {
            let c = bins[(v.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
            for k in 0..3 {
                fine[c[k] as usize][k] += d;
                coarse[c[k] as usize / (FINE / COARSE)][k] += d;
            }
        };
        for (j, s) in spans.iter().enumerate() {
            for x in -s..=*s {
                put(x, y + j as isize - r, 1, &mut fine, &mut coarse);
            }
        }
        for x in 0..w {
            for k in 0..3 {
                let mut left = (total / 2 + 1) as i32;
                let mut b = 0;
                while coarse[b][k] < left && b + 1 < COARSE {
                    left -= coarse[b][k];
                    b += 1;
                }
                let mut i = b * (FINE / COARSE);
                while fine[i][k] < left && i + 1 < FINE {
                    left -= fine[i][k];
                    i += 1;
                }
                row[x as usize][k] = i as f32 / (FINE - 1) as f32;
            }
            for (j, s) in spans.iter().enumerate() {
                let v = y + j as isize - r;
                put(x - s, v, -1, &mut fine, &mut coarse);
                put(x + s + 1, v, 1, &mut fine, &mut coarse);
            }
        }
    });
    out
}

/// The largest value within `radius` (the smallest with `low`), in a disc or
/// a square, per channel.
pub(crate) fn spread_max<const N: usize>(
    w: usize,
    h: usize,
    src: &[[f32; N]],
    radius: f32,
    round: bool,
    low: bool,
) -> Vec<[f32; N]> {
    let r = radius.round().max(1.) as usize;
    let better = |a: f32, b: f32| if low { a.min(b) } else { a.max(b) };
    // Sliding extreme of one row over 2k+1 values (van Herk).
    let slide = |row: &[[f32; N]],
                 k: usize,
                 out: &mut Vec<[f32; N]>,
                 a: &mut Vec<[f32; N]>,
                 b: &mut Vec<[f32; N]>| {
        let size = 2 * k + 1;
        let n = row.len() + 2 * k;
        let edge = if low {
            f32::INFINITY
        } else {
            f32::NEG_INFINITY
        };
        let at = |i: usize| {
            if i < k || i >= k + row.len() {
                [edge; N]
            } else {
                row[i - k]
            }
        };
        a.clear();
        a.resize(n, [edge; N]);
        b.clear();
        b.resize(n, [edge; N]);
        for i in 0..n {
            a[i] = if i % size == 0 {
                at(i)
            } else {
                std::array::from_fn(|c| better(a[i - 1][c], at(i)[c]))
            };
        }
        for i in (0..n).rev() {
            b[i] = if i + 1 == n || (i + 1) % size == 0 {
                at(i)
            } else {
                std::array::from_fn(|c| better(b[i + 1][c], at(i)[c]))
            };
        }
        out.clear();
        out.extend(
            (0..row.len()).map(|x| std::array::from_fn(|c| better(b[x][c], a[x + 2 * k][c]))),
        );
    };
    let mut out = src.to_vec();
    out.par_chunks_mut(w).enumerate().for_each(|(y, line)| {
        let (mut m, mut a, mut b) = (vec![], vec![], vec![]);
        for d in -(r as isize)..=r as isize {
            let v = y as isize + d;
            if v < 0 || v >= h as isize {
                continue;
            }
            let k = if round {
                ((radius + 0.35).powi(2) - (d * d) as f32).max(0.).sqrt() as usize
            } else {
                r
            };
            slide(
                &src[v as usize * w..(v as usize + 1) * w],
                k,
                &mut m,
                &mut a,
                &mut b,
            );
            for (o, n) in line.iter_mut().zip(&m) {
                for c in 0..N {
                    o[c] = better(o[c], n[c]);
                }
            }
        }
    });
    out
}
pub(crate) fn maximum(p: &Pic, radius: f32, round: bool, low: bool) -> Pic {
    Pic {
        w: p.w,
        h: p.h,
        px: spread_max(p.w, p.h, &p.px, radius, round, low),
    }
}

/// A painted look: each pixel takes the colour of the calmest patch around
/// it, so areas become even and edges stay. `sharp` 0..1.
pub(crate) fn paint(p: &Pic, radius: f32, sharp: f32) -> Pic {
    if radius < 0.6 {
        return p.clone();
    }
    let r = (radius * 0.5).round().max(1.) as usize;
    let with: Vec<[f32; 4]> =
        p.px.par_iter()
            .map(|c| {
                let l = luma(*c);
                [c[0], c[1], c[2], l * l]
            })
            .collect();
    // Two passes make the patches round instead of square.
    let half = r.div_ceil(2);
    let means = box_blur(p.w, p.h, &box_blur(p.w, p.h, &with, half), half);
    let steps: [(f32, f32); 8] = std::array::from_fn(|i| {
        let a = i as f32 * std::f32::consts::FRAC_PI_4 + 0.39;
        (a.cos() * r as f32 * 1.2, a.sin() * r as f32 * 1.2)
    });
    let power = 2. + 6. * sharp;
    p.map(|x, y, c| {
        let mut sum = [0.; 3];
        let mut total = 0.;
        for (dx, dy) in steps {
            let u = (x as f32 + dx).round().clamp(0., p.w as f32 - 1.) as usize;
            let v = (y as f32 + dy).round().clamp(0., p.h as f32 - 1.) as usize;
            let m = means[v * p.w + u];
            let l = luma([m[0], m[1], m[2]]);
            let variance = (m[3] - l * l).max(0.);
            let k = (1. / (1e-4 + variance)).powf(power * 0.5);
            total += k;
            for i in 0..3 {
                sum[i] += m[i] * k;
            }
        }
        if total > 0. && total.is_finite() {
            sum.map(|s| s / total)
        } else {
            c
        }
    })
}

/// The direction along the edges at every pixel, as (cos, sin), smoothed over
/// `sigma` so that strokes follow shapes.
pub(crate) fn flow(p: &Pic, sigma: f32) -> Vec<[f32; 2]> {
    let g = p.gray().blur(1.);
    let mut t = vec![[0f32; 3]; p.w * p.h];
    t.par_chunks_mut(p.w).enumerate().for_each(|(y, row)| {
        for (x, v) in row.iter_mut().enumerate() {
            let (dx, dy) = g.slope(x, y);
            *v = [dx * dx, dy * dy, dx * dy];
        }
    });
    let soft = Field::new(p.w, p.h, sigma.max(0.6), |i| t[i]);
    (0..t.len())
        .into_par_iter()
        .map(|i| {
            let [xx, yy, xy] = soft.sample(i);
            let a = 0.5 * (2. * xy).atan2(xx - yy) + std::f32::consts::FRAC_PI_2;
            [a.cos(), a.sin()]
        })
        .collect()
}

/// The mean along a line through every pixel. `dir` gives its direction.
pub(crate) fn streak(p: &Pic, half: f32, dir: impl Fn(usize, usize) -> (f32, f32) + Sync) -> Pic {
    if half < 0.5 {
        return p.clone();
    }
    let n = (half.ceil() as i32).min(48);
    let step = half / n as f32;
    p.map(|x, y, _| {
        let (dx, dy) = dir(x, y);
        let mut sum = [0.; 3];
        for i in -n..=n {
            let c = p.at(
                x as f32 + 0.5 + dx * step * i as f32,
                y as f32 + 0.5 + dy * step * i as f32,
            );
            for k in 0..3 {
                sum[k] += c[k];
            }
        }
        sum.map(|s| s / (2 * n + 1) as f32)
    })
}

/// A number 0..1 for a grid point: the same on every machine.
pub(crate) fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut n = (x as u32)
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add((y as u32).wrapping_mul(0x85EB_CA77))
        .wrapping_add(seed.wrapping_mul(0xC2B2_AE3D));
    n ^= n >> 15;
    n = n.wrapping_mul(0x2C1B_3C6D);
    n ^= n >> 12;
    n = n.wrapping_mul(0x297A_2D39);
    n ^= n >> 15;
    (n >> 8) as f32 / 16_777_215.
}
/// Smooth random values, one hill per unit.
pub(crate) fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let (ix, iy) = (fx as i32, fy as i32);
    let s = |t: f32| t * t * t * (t * (t * 6. - 15.) + 10.);
    let (tx, ty) = (s(x - fx), s(y - fy));
    let top = lerp(hash(ix, iy, seed), hash(ix + 1, iy, seed), tx);
    let bottom = lerp(hash(ix, iy + 1, seed), hash(ix + 1, iy + 1, seed), tx);
    lerp(top, bottom, ty)
}
/// Cloud-like noise from several sizes, about 0..1.
pub(crate) fn clouds(x: f32, y: f32, seed: u32, layers: u32) -> f32 {
    let (mut sum, mut total, mut k, mut f) = (0., 0., 1., 1.);
    for i in 0..layers {
        // Turning each layer hides the grid.
        let a = 0.6 * i as f32;
        let (s, c) = a.sin_cos();
        sum += noise(
            (x * c - y * s) * f + 17.3 * i as f32,
            (x * s + y * c) * f,
            seed + i,
        ) * k;
        total += k;
        k *= 0.5;
        f *= 2.03;
    }
    sum / total
}
/// Bell-shaped random value around 0 with a spread of 1.
pub(crate) fn gauss(x: i32, y: i32, seed: u32) -> f32 {
    let a = hash(x, y, seed).max(1e-6);
    let b = hash(x, y, seed ^ 0x5bd1);
    (-2. * a.ln()).sqrt() * (std::f32::consts::TAU * b).cos()
}
/// Grain of `size` pixels, about -1..1 (spread 1 with `bell`).
pub(crate) fn grain(x: f32, y: f32, size: f32, seed: u32, bell: bool) -> f32 {
    let one = |x: i32, y: i32| {
        if bell {
            gauss(x, y, seed)
        } else {
            hash(x, y, seed) * 2. - 1.
        }
    };
    if size <= 1. {
        return one(x as i32, y as i32);
    }
    let (u, v) = (x / size, y / size);
    let (fx, fy) = (u.floor(), v.floor());
    let (ix, iy) = (fx as i32, fy as i32);
    let (tx, ty) = (u - fx, v - fy);
    let k = [
        (1. - tx) * (1. - ty),
        tx * (1. - ty),
        (1. - tx) * ty,
        tx * ty,
    ];
    let sum = one(ix, iy) * k[0]
        + one(ix + 1, iy) * k[1]
        + one(ix, iy + 1) * k[2]
        + one(ix + 1, iy + 1) * k[3];
    // Mixing four values makes them calmer: bring the strength back.
    sum / (k[0] * k[0] + k[1] * k[1] + k[2] * k[2] + k[3] * k[3]).sqrt()
}

/// The cell a point falls in when seeds are scattered on a grid.
pub(crate) struct Cell {
    /// The seed, in pixels.
    pub x: f32,
    pub y: f32,
    /// A number that stays the same over the cell.
    pub id: (i32, i32),
    /// Distance to the seed, and how much farther the next one is, in pixels.
    pub near: f32,
    pub gap: f32,
}
pub(crate) fn cell(x: f32, y: f32, size: f32, seed: u32) -> Cell {
    let (gx, gy) = ((x / size).floor() as i32, (y / size).floor() as i32);
    let mut best = Cell {
        x,
        y,
        id: (gx, gy),
        near: f32::MAX,
        gap: 0.,
    };
    let mut second = f32::MAX;
    for j in gy - 1..=gy + 1 {
        for i in gx - 1..=gx + 1 {
            let sx = (i as f32 + 0.1 + 0.8 * hash(i, j, seed)) * size;
            let sy = (j as f32 + 0.1 + 0.8 * hash(i, j, seed + 71)) * size;
            let d = (sx - x).hypot(sy - y);
            if d < best.near {
                second = best.near;
                best = Cell {
                    x: sx,
                    y: sy,
                    id: (i, j),
                    near: d,
                    gap: 0.,
                };
            } else if d < second {
                second = d;
            }
        }
    }
    best.gap = second - best.near;
    best
}

/// Hue 0..360, saturation and lightness 0..1.
pub(crate) fn to_hsl(c: Px) -> Px {
    let max = c[0].max(c[1]).max(c[2]);
    let min = c[0].min(c[1]).min(c[2]);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d < 1e-6 {
        return [0., 0., l];
    }
    let s = if l > 0.5 {
        d / (2. - max - min).max(1e-6)
    } else {
        d / (max + min).max(1e-6)
    };
    let h = if max == c[0] {
        (c[1] - c[2]) / d + if c[1] < c[2] { 6. } else { 0. }
    } else if max == c[1] {
        (c[2] - c[0]) / d + 2.
    } else {
        (c[0] - c[1]) / d + 4.
    };
    [h * 60., s, l]
}
pub(crate) fn from_hsl(c: Px) -> Px {
    let (h, s, l) = (
        c[0].rem_euclid(360.) / 60.,
        c[1].clamp(0., 1.),
        c[2].clamp(0., 1.),
    );
    let a = s * l.min(1. - l);
    let one = |n: f32| {
        let k = (n + h * 2.) % 12.;
        l - a * (k - 3.).min(9. - k).clamp(-1., 1.)
    };
    [one(0.), one(8.), one(4.)]
}
/// Change the brightness of a colour to `y` and keep its tint.
pub(crate) fn with_luma(c: Px, y: f32) -> Px {
    let d = y - luma(c);
    let c = c.map(|v| v + d);
    let lo = c[0].min(c[1]).min(c[2]);
    let hi = c[0].max(c[1]).max(c[2]);
    let y = y.clamp(0., 1.);
    if lo < 0. {
        return c.map(|v| y + (v - y) * y / (y - lo).max(1e-6));
    }
    if hi > 1. {
        return c.map(|v| y + (v - y) * (1. - y) / (hi - y).max(1e-6));
    }
    c
}

/// The exact distance of every pixel to the nearest one where `inside` is
/// true, in pixels.
pub(crate) fn distance(w: usize, h: usize, inside: impl Fn(usize) -> bool + Sync) -> Vec<f32> {
    const FAR: f32 = 1e12;
    // Lower envelope of parabolas, one line at a time (Felzenszwalb).
    fn line(f: &mut [f32], v: &mut Vec<usize>, z: &mut Vec<f32>, out: &mut Vec<f32>) {
        let n = f.len();
        v.clear();
        z.clear();
        out.clear();
        for q in 0..n {
            if f[q] >= FAR {
                continue;
            }
            loop {
                let Some(&p) = v.last() else {
                    v.push(q);
                    z.push(f32::NEG_INFINITY);
                    break;
                };
                let s = ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32))
                    / (2. * (q as f32 - p as f32));
                if s <= *z.last().unwrap_or(&f32::NEG_INFINITY) {
                    v.pop();
                    z.pop();
                } else {
                    v.push(q);
                    z.push(s);
                    break;
                }
            }
        }
        if v.is_empty() {
            return;
        }
        let mut k = 0;
        for q in 0..n {
            while k + 1 < v.len() && z[k + 1] < q as f32 {
                k += 1;
            }
            let d = q as f32 - v[k] as f32;
            out.push(d * d + f[v[k]]);
        }
        f.copy_from_slice(out);
    }
    let run = |data: &mut [f32], n: usize| {
        data.par_chunks_mut(n).for_each_init(
            || (vec![], vec![], vec![]),
            |(v, z, out), row| line(row, v, z, out),
        );
    };
    let turn = |data: &[f32], w: usize, h: usize| {
        let mut out = vec![0.; w * h];
        out.par_chunks_mut(h).enumerate().for_each(|(x, col)| {
            for (y, v) in col.iter_mut().enumerate() {
                *v = data[y * w + x];
            }
        });
        out
    };
    let mut d: Vec<f32> = (0..w * h)
        .into_par_iter()
        .map(|i| if inside(i) { 0. } else { FAR })
        .collect();
    run(&mut d, w);
    let mut d = turn(&d, w, h);
    run(&mut d, h);
    let mut d = turn(&d, h, w);
    d.par_iter_mut().for_each(|v| *v = v.min(FAR).sqrt());
    d
}
