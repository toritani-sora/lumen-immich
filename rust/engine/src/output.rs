//! Final conversion of float results to stored samples.
//!
//! 16-bit files round to the nearest level. 8-bit previews, JPEG and WebP add
//! a fixed, position-based dither before rounding, which breaks smooth skies
//! and vignettes into fine grain instead of visible bands. The pattern depends
//! only on the pixel position, so the same edit always produces the same file.
// max/min map NaN to 0, where clamp would keep it.
#![allow(clippy::manual_clamp)]
use crate::Rgb16Image;
use image::{Rgb32FImage, RgbImage};
use rayon::prelude::*;

/// Round 0.0 to 1.0 floats to 16-bit samples. NaN becomes 0.
pub fn quantize16(img: &Rgb32FImage) -> Rgb16Image {
    let data = img
        .as_raw()
        .par_iter()
        .map(|&v| (v.max(0.).min(1.) * 65535.).round() as u16)
        .collect();
    Rgb16Image::from_raw(img.width(), img.height(), data).expect("same dimensions")
}

/// Interleaved gradient noise (Jimenez 2014), uniform on [0, 1). Each channel
/// uses a shifted position so the grain does not tint neutral gradients.
#[inline]
fn threshold(x: u32, y: u32, channel: u32) -> f32 {
    let x = (x + channel * 23) as f32;
    let y = (y + channel * 41) as f32;
    let f = (0.067_110_56 * x + 0.005_837_15 * y).fract();
    (52.982_918 * f).fract()
}

fn dither_rows(width: u32, height: u32, sample: impl Fn(usize) -> f32 + Sync) -> RgbImage {
    let w = width as usize;
    let mut out = RgbImage::new(width, height);
    out.as_mut()
        .par_chunks_mut(w * 3)
        .enumerate()
        .for_each(|(y, row)| {
            for (i, p) in row.iter_mut().enumerate() {
                let (x, c) = ((i / 3) as u32, (i % 3) as u32);
                let v = sample(y * w * 3 + i).max(0.).min(1.) * 255.;
                // floor(v + u) with u uniform on [0, 1) is unbiased rounding.
                *p = (v + threshold(x, y as u32, c)).floor().min(255.) as u8;
            }
        });
    out
}

/// Convert 0.0 to 1.0 floats to dithered 8-bit RGB.
pub fn dither8(img: &Rgb32FImage) -> RgbImage {
    let raw = img.as_raw();
    dither_rows(img.width(), img.height(), |i| raw[i])
}

/// Convert 16-bit samples to dithered 8-bit RGB.
pub fn dither8_from16(img: &Rgb16Image) -> RgbImage {
    let raw = img.as_raw();
    dither_rows(img.width(), img.height(), |i| f32::from(raw[i]) / 65535.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dither_is_unbiased_and_deterministic() {
        // A level between two 8-bit codes averages back to the original value.
        let level = 100.3 / 255.;
        let img = Rgb32FImage::from_pixel(256, 256, image::Rgb([level; 3]));
        let out = dither8(&img);
        let mean =
            out.as_raw().iter().map(|&v| f64::from(v)).sum::<f64>() / out.as_raw().len() as f64;
        assert!((mean - 100.3).abs() < 0.02, "{mean}");
        assert!(out.as_raw().iter().all(|&v| v == 100 || v == 101));
        assert_eq!(out, dither8(&img));
        // Exact codes stay exact, and the ends never wrap.
        for v in [0u8, 1, 128, 254, 255] {
            let one = Rgb32FImage::from_pixel(9, 9, image::Rgb([f32::from(v) / 255.; 3]));
            assert!(dither8(&one).as_raw().iter().all(|&o| o == v), "{v}");
        }
        let over = Rgb32FImage::from_pixel(4, 4, image::Rgb([1.5, -0.2, f32::NAN]));
        assert!(dither8(&over).pixels().all(|p| p.0 == [255, 0, 0]));
    }

    #[test]
    fn sixteen_bit_paths_agree() {
        let img = Rgb32FImage::from_fn(64, 4, |x, _| image::Rgb([x as f32 / 63.; 3]));
        let q = quantize16(&img);
        assert_eq!(q.get_pixel(63, 0).0, [65535; 3]);
        assert_eq!(q.get_pixel(0, 0).0, [0; 3]);
        // Rounding to 16 bits first may move a sample across a dither threshold.
        let (a, b) = (dither8_from16(&q), dither8(&img));
        assert!(
            a.as_raw()
                .iter()
                .zip(b.as_raw())
                .all(|(x, y)| x.abs_diff(*y) <= 1)
        );
    }
}
