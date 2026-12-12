use crate::Rgb16Image;
use rayon::prelude::*;

pub fn reflect(x: isize, n: usize) -> usize {
    if n == 1 {
        return 0;
    }
    let period = 2 * (n - 1);
    let j = x.rem_euclid(period as isize) as usize;
    j.min(period - j)
}

#[derive(Clone, Copy)]
pub struct Axis {
    a: usize,
    b: usize,
    t: f32,
}
impl Axis {
    pub fn new(x: f32, width: usize) -> Self {
        let x = x.clamp(0., (width - 1) as f32);
        let a = x as usize;
        Self {
            a,
            b: (a + 1).min(width - 1),
            t: x - a as f32,
        }
    }
    pub fn scaled(i: usize, src: usize, dst: usize) -> Self {
        Self::new((i as f32 + 0.5) * (src as f32 / dst as f32) - 0.5, src)
    }
    fn blend(self, a: f32, b: f32) -> f32 {
        a + self.t * (b - a)
    }
}
pub fn sample(src: &[f32], stride: usize, x: Axis, y: Axis) -> f32 {
    let row = |j| x.blend(src[j * stride + x.a], src[j * stride + x.b]);
    y.blend(row(y.a), row(y.b))
}

pub fn resize_plane(src: &[f32], w: usize, h: usize, dw: usize, dh: usize) -> Vec<f32> {
    let xs: Vec<_> = (0..dw).map(|x| Axis::scaled(x, w, dw)).collect();
    let mut dst = vec![0.; dw * dh];
    dst.par_chunks_mut(dw).enumerate().for_each(|(y, row)| {
        let iy = Axis::scaled(y, h, dh);
        for (pixel, &ix) in row.iter_mut().zip(&xs) {
            *pixel = sample(src, w, ix, iy);
        }
    });
    dst
}

/// Box averaging for camera-size inputs, bilinear resampling on small crops.
/// The model expects RGB [0,1] in planar order.
pub fn planar(img: &Rgb16Image, dw: usize, dh: usize) -> Vec<f32> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w < dw || h < dh {
        let rgb = image::imageops::resize(
            img,
            dw as u32,
            dh as u32,
            image::imageops::FilterType::Triangle,
        );
        let mut out = vec![0.; dw * dh * 3];
        for (i, pixel) in rgb.as_raw().as_chunks::<3>().0.iter().enumerate() {
            for c in 0..3 {
                out[i + c * dw * dh] = pixel[c] as f32 / 65535.;
            }
        }
        return out;
    }
    let mut out = vec![0.; dw * dh * 3];
    let src = img.as_raw();
    out.par_chunks_mut(dw).enumerate().for_each(|(yc, row)| {
        let (c, y) = (yc / dh, yc % dh);
        let y0 = y * h / dh;
        let y1 = (y + 1) * h / dh;
        for (x, target) in row.iter_mut().enumerate() {
            let x0 = x * w / dw;
            let x1 = (x + 1) * w / dw;
            let mut sum = 0u64;
            for py in y0..y1 {
                let start = (py * w + x0) * 3 + c;
                for i in 0..x1 - x0 {
                    sum += src[start + 3 * i] as u64;
                }
            }
            *target = sum as f32 / (65535. * ((y1 - y0) * (x1 - x0)) as f32);
        }
    });
    out
}

/// Separable reflected box filter. A sliding sum avoids a kernel-sized
/// multiply count and uses double precision to avoid drift across rows.
pub fn mean(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut tmp = vec![0.; w * h];
    let mut dst = vec![0.; w * h];
    let inv = 1. / (2 * r + 1) as f64;
    let r = r as isize;
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let mut sum = (-r..=r).map(|x| row[reflect(x, w)] as f64).sum::<f64>();
        for x in 0..w {
            tmp[x * h + y] = (sum * inv) as f32;
            let x = x as isize;
            sum += row[reflect(x + r + 1, w)] as f64 - row[reflect(x - r, w)] as f64;
        }
    }
    for x in 0..w {
        let col = &tmp[x * h..(x + 1) * h];
        let mut sum = (-r..=r).map(|y| col[reflect(y, h)] as f64).sum::<f64>();
        for y in 0..h {
            dst[y * w + x] = (sum * inv) as f32;
            let y = y as isize;
            sum += col[reflect(y + r + 1, h)] as f64 - col[reflect(y - r, h)] as f64;
        }
    }
    dst
}
