//! Normalized brush strokes, erasing and traditional spot healing.

use crate::{
    Rgb16Image,
    settings::{flag, number},
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::collections::VecDeque;

fn stamp(mask: &mut [u8], w: usize, h: usize, cx: f32, cy: f32, r: f32, ink: u8) {
    let min_y = (cy - r).ceil() as usize;
    let max_y = ((cy + r) as usize).min(h - 1);
    for y in min_y..=max_y {
        let d = y as f32 - cy;
        let span = (r * r - d * d).max(0.).sqrt();
        let left = (cx - span).ceil() as usize;
        let right = ((cx + span) as usize).min(w - 1);
        if left <= right {
            mask[y * w + left..=y * w + right].fill(ink);
        }
    }
}

pub(crate) fn paint(w: usize, h: usize, strokes: &Value) -> Result<Vec<u8>> {
    let mut area = vec![0; w * h];
    for stroke in strokes.as_array().into_iter().flatten().take(500) {
        let diameter = number(stroke, "size", 0.001, 0.5, 0.04) as f32 * w.min(h) as f32;
        let radius = (diameter * 0.5).max(0.75);
        let ink = if flag(stroke, "erase") { 0 } else { 255 };
        let points = stroke["p"].as_array().context("ブラシの軌跡が無効です。")?;
        let mut previous: Option<(f32, f32)> = None;
        for p in points.iter().take(3000) {
            let axis = |i: usize, size: usize| -> Result<f32> {
                Ok(p[i]
                    .as_f64()
                    .context("ブラシの座標が無効です。")?
                    .clamp(0., 1.) as f32
                    * (size - 1) as f32)
            };
            let (x, y) = (axis(0, w)?, axis(1, h)?);
            if let Some((a, b)) = previous {
                let length = (x - a).hypot(y - b);
                // Limit the sagitta between successive brush dabs to a
                // fraction of a pixel, including on full-size exports.
                let count = (length / radius.sqrt()).ceil() as usize;
                for i in 1..count {
                    let t = i as f32 / count as f32;
                    stamp(
                        &mut area,
                        w,
                        h,
                        a + (x - a) * t,
                        b + (y - b) * t,
                        radius,
                        ink,
                    );
                }
            }
            stamp(&mut area, w, h, x, y, radius, ink);
            previous = Some((x, y));
        }
    }
    Ok(area)
}

fn neighbours(index: usize, w: usize, h: usize) -> impl Iterator<Item = usize> {
    let (x, y) = (index % w, index / w);
    (y.saturating_sub(1)..=(y + 1).min(h - 1))
        .flat_map(move |v| (x.saturating_sub(1)..=(x + 1).min(w - 1)).map(move |u| v * w + u))
        .filter(move |i| *i != index)
}

// Propagate the immediate surround into the painted area. Unselected
// pixels, including protected islands from the eraser, remain exact.
fn heal(rgb: &mut Rgb16Image, mut area: Vec<u8>) -> Result<()> {
    let (w, h) = (rgb.width() as usize, rgb.height() as usize);
    let mut front = VecDeque::new();
    for i in 0..area.len() {
        if area[i] == 255 && neighbours(i, w, h).any(|j| area[j] == 0) {
            area[i] = 1;
            front.push_back(i);
        }
    }
    ensure!(!front.is_empty(), "修復に使用する背景を残してください。");
    let pixels: &mut [u16] = rgb.as_mut();
    while let Some(i) = front.pop_front() {
        let mut sum = [0u32; 3];
        let mut total = 0;
        for j in neighbours(i, w, h) {
            if area[j] == 255 {
                area[j] = 1;
                front.push_back(j);
            } else if area[j] == 0 {
                let weight = if i % w == j % w || i / w == j / w {
                    4
                } else {
                    3
                };
                total += weight;
                for c in 0..3 {
                    sum[c] += u32::from(pixels[3 * j + c]) * weight;
                }
            }
        }
        if let Some(divisor) = std::num::NonZeroU32::new(total) {
            for c in 0..3 {
                pixels[3 * i + c] = ((sum[c] + total / 2) / divisor) as u16;
            }
            area[i] = 0;
        }
    }
    Ok(())
}

pub(crate) fn repair(mut rgb: Rgb16Image, s: &Value) -> Result<Rgb16Image> {
    if s["heal"]
        .as_array()
        .is_some_and(|strokes| !strokes.is_empty())
    {
        let mask = paint(rgb.width() as usize, rgb.height() as usize, &s["heal"])?;
        if mask.contains(&255) {
            if flag(s, "aiHeal") {
                return lumen_ai::remove(&rgb, &mask);
            }
            heal(&mut rgb, mask)?;
        }
    }
    Ok(rgb)
}
