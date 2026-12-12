//! Area subsampling and separable Gaussian filtering for large-radius effects.

use rayon::prelude::*;

pub(crate) struct Field<const N: usize> {
    data: Vec<[f32; N]>,
    width: usize,
    height: usize,
    stride: usize,
    step: usize,
}

impl<const N: usize> Field<N> {
    pub(crate) fn new(
        w: usize,
        h: usize,
        sigma: f32,
        source: impl Fn(usize) -> [f32; N] + Sync,
    ) -> Self {
        // Keep the kernel small even on 60 MP originals. Each input pixel is
        // included in the downsample so a pinprick highlight still glows.
        let step = ((sigma / 4.).ceil() as usize).max(1);
        let (width, height) = (w.div_ceil(step), h.div_ceil(step));
        let sigma = sigma / step as f32;
        let mut data = vec![[0.; N]; width * height];
        data.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
            for (x, sample) in row.iter_mut().enumerate() {
                if step == 1 {
                    *sample = source(y * w + x);
                    continue;
                }
                let (x0, y0) = (x * step, y * step);
                let (x1, y1) = ((x0 + step).min(w), (y0 + step).min(h));
                for v in y0..y1 {
                    for u in x0..x1 {
                        let px = source(v * w + u);
                        for k in 0..N {
                            sample[k] += px[k];
                        }
                    }
                }
                let area = ((x1 - x0) * (y1 - y0)) as f32;
                for a in sample {
                    *a /= area;
                }
            }
        });
        if sigma >= 0.4 {
            let radius = (3. * sigma).ceil() as usize;
            let mut kernel: Vec<f32> = (0..=radius * 2)
                .map(|i| {
                    let x = (i as f32 - radius as f32) / sigma;
                    (-0.5 * x * x).exp()
                })
                .collect();
            let total: f32 = kernel.iter().sum();
            for k in &mut kernel {
                *k /= total;
            }
            let mut tmp = vec![[0.; N]; data.len()];
            for vertical in [false, true] {
                tmp.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
                    for (x, px) in row.iter_mut().enumerate() {
                        let mut value = [0.; N];
                        for (i, &k) in kernel.iter().enumerate() {
                            let pos = if vertical {
                                (y + i).saturating_sub(radius).min(height - 1) * width + x
                            } else {
                                y * width + (x + i).saturating_sub(radius).min(width - 1)
                            };
                            for c in 0..N {
                                value[c] += k * data[pos][c];
                            }
                        }
                        *px = value;
                    }
                });
                std::mem::swap(&mut data, &mut tmp);
            }
        }
        Self {
            data,
            width,
            height,
            stride: w,
            step,
        }
    }

    #[inline]
    pub(crate) fn sample(&self, i: usize) -> [f32; N] {
        if self.step == 1 {
            return self.data[i];
        }
        let axis = |pos: usize, size: usize| {
            let f = ((pos as f32 + 0.5) / self.step as f32 - 0.5).clamp(0., (size - 1) as f32);
            let start = f as usize;
            (start, (start + 1).min(size - 1), f - start as f32)
        };
        let (x0, x1, dx) = axis(i % self.stride, self.width);
        let (y0, y1, dy) = axis(i / self.stride, self.height);
        let blend = |a: f32, b: f32, t: f32| a + (b - a) * t;
        std::array::from_fn(|c| {
            let row = |y: usize| {
                blend(
                    self.data[y * self.width + x0][c],
                    self.data[y * self.width + x1][c],
                    dx,
                )
            };
            blend(row(y0), row(y1), dy)
        })
    }
}
