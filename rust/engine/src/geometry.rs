use crate::{
    Rgb16Image,
    settings::{flag, number},
};
use anyhow::{Context, Result, ensure};
use image::{ImageBuffer, Pixel, imageops};
use rayon::prelude::*;
use serde_json::Value;

fn cubic(t: f32) -> [f32; 4] {
    let t2 = t * t;
    let t3 = t * t2;
    [
        -0.5 * t + t2 - 0.5 * t3,
        1. - 2.5 * t2 + 1.5 * t3,
        0.5 * t + 2. * t2 - 1.5 * t3,
        -0.5 * t2 + 0.5 * t3,
    ]
}

fn straighten(input: &Rgb16Image, angle: f32) -> Rgb16Image {
    let (w, h) = (input.width() as usize, input.height() as usize);
    let (cx, cy) = ((w - 1) as f32 * 0.5, (h - 1) as f32 * 0.5);
    let (sin, cos) = angle.to_radians().sin_cos();
    let scale = cos + sin.abs() * w.max(h) as f32 / w.min(h) as f32;
    let (cs, sn) = (cos / scale, sin / scale);
    let mut output = Rgb16Image::new(input.width(), input.height());
    let src: &[u16] = input.as_raw();
    output
        .as_mut()
        .par_chunks_mut(w * 3)
        .enumerate()
        .for_each(|(y, row)| {
            let dy = y as f32 - cy;
            for (x, pix) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let dx = x as f32 - cx;
                let u = (dx * cs + dy * sn + cx).clamp(0., (w - 1) as f32);
                let v = (dy * cs - dx * sn + cy).clamp(0., (h - 1) as f32);
                let (a, b) = (u as usize, v as usize);
                let sx = cubic(u - a as f32);
                let sy = cubic(v - b as f32);
                let mut val = [0.; 3];
                for (iy, &ky) in sy.iter().enumerate() {
                    let yy = (b + iy).saturating_sub(1).min(h - 1);
                    for (ix, &kx) in sx.iter().enumerate() {
                        let xx = (a + ix).saturating_sub(1).min(w - 1);
                        let j = (yy * w + xx) * 3;
                        for c in 0..3 {
                            val[c] += src[j + c] as f32 * kx * ky;
                        }
                    }
                }
                for c in 0..3 {
                    pix[c] = val[c].round() as u16;
                }
            }
        });
    output
}

pub(crate) fn transform(rgb: Rgb16Image, s: &Value) -> Result<Rgb16Image> {
    let angle = number(s, "angle", -45., 45., 0.) as f32;
    let rgb = turn_and_flip(rgb, s)?;
    let rgb = if angle != 0. {
        straighten(&rgb, angle)
    } else {
        rgb
    };
    crate::canvas::apply(crop(rgb, s)?, s)
}

/// Turns, flips and the crop, which copy pixels exactly, for any pixel type.
/// Straightening is left out: callers check that the angle is zero.
pub(crate) fn transform_exact<P>(
    rgb: ImageBuffer<P, Vec<P::Subpixel>>,
    s: &Value,
) -> Result<ImageBuffer<P, Vec<P::Subpixel>>>
where
    P: Pixel + 'static,
{
    crop(turn_and_flip(rgb, s)?, s)
}

fn turn_and_flip<P>(
    rgb: ImageBuffer<P, Vec<P::Subpixel>>,
    s: &Value,
) -> Result<ImageBuffer<P, Vec<P::Subpixel>>>
where
    P: Pixel + 'static,
{
    ensure!(
        rgb.width() > 0 && rgb.height() > 0,
        "画像サイズが無効です。"
    );
    let mut rgb = match (number(s, "turn", -4., 4., 0.) as i32).rem_euclid(4) {
        1 => imageops::rotate90(&rgb),
        2 => imageops::rotate180(&rgb),
        3 => imageops::rotate270(&rgb),
        _ => rgb,
    };
    if flag(s, "flipX") {
        imageops::flip_horizontal_in_place(&mut rgb);
    }
    if flag(s, "flipY") {
        imageops::flip_vertical_in_place(&mut rgb);
    }
    Ok(rgb)
}

fn crop<P>(
    rgb: ImageBuffer<P, Vec<P::Subpixel>>,
    s: &Value,
) -> Result<ImageBuffer<P, Vec<P::Subpixel>>>
where
    P: Pixel + 'static,
{
    if s["crop"].is_null() {
        return Ok(rgb);
    }
    let (w, h) = rgb.dimensions();
    let coordinate = |i: usize, size: u32| -> Result<u32> {
        let v = s["crop"][i].as_f64().context("切り抜き範囲が無効です。")?;
        Ok((v.clamp(0., 1.) * f64::from(size)).round() as u32)
    };
    let (x, y, r, b) = (
        coordinate(0, w)?,
        coordinate(1, h)?,
        coordinate(2, w)?,
        coordinate(3, h)?,
    );
    ensure!(r > x && b > y, "切り抜き範囲が小さすぎます。");
    Ok(imageops::crop_imm(&rgb, x, y, r - x, b - y).to_image())
}
