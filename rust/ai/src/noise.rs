use crate::{
    pixels::{mean, reflect},
    Rgb16Image, DENOISE,
};
use anyhow::{bail, ensure, Result};

const TILE: usize = 384;
const N: usize = TILE * TILE;
const BORDER: usize = 16;
const CORE: usize = TILE - 2 * BORDER;
const OVERLAP: usize = 32;
const STEP: usize = CORE - OVERLAP;

fn tile_residual(tile: &[f32]) -> Result<Vec<f32>> {
    // Diagonal Haar coefficients estimate noise without including most edges.
    let mut diagonal = Vec::with_capacity(3 * N / 4);
    for row in tile.as_chunks::<{ 2 * TILE }>().0 {
        for i in (0..TILE).step_by(2) {
            diagonal.push((row[i] + row[i + TILE + 1] - row[i + 1] - row[i + TILE]).abs() * 0.5);
        }
    }
    let mid = diagonal.len() / 2;
    let sigma = *diagonal.select_nth_unstable_by(mid, f32::total_cmp).1 / 0.67449;
    let mut scale = (0.035 / sigma.max(1e-6)).min(1.);
    let mut residual = vec![0.; tile.len()];
    for attempt in 0..3 {
        let input: Vec<_> = tile.iter().map(|v| (v - 0.5) * scale + 0.5).collect();
        let clean = DENOISE.predict(&input, TILE, TILE, None)?;
        ensure!(
            clean.len() == input.len(),
            "NAFNet 出力のサイズが無効です。"
        );
        let mut max_delta = 0f32;
        for ((r, raw), processed) in residual.iter_mut().zip(input).zip(clean) {
            *r = (raw - processed) / scale;
            max_delta = max_delta.max(r.abs());
        }
        if max_delta <= 1.25 {
            break;
        }
        if attempt == 2 {
            bail!("安定した推論結果を得られませんでした。")
        }
        scale *= 0.5;
    }
    // Remove local colour bias and protect edges using a partially cleaned
    // image as a guide for a three-channel Sobel gradient.
    for channel in residual.as_chunks_mut::<N>().0 {
        let low = mean(channel, TILE, TILE, 15);
        for (r, b) in channel.iter_mut().zip(low) {
            *r -= 0.8 * b;
        }
    }
    let guide: Vec<_> = tile
        .iter()
        .zip(&residual)
        .map(|(&v, &r)| v - 0.55 * r)
        .collect();
    let floor = 0.02f32.max(2.15 * sigma).powi(2);
    for y in BORDER..TILE - BORDER {
        for x in BORDER..TILE - BORDER {
            let i = y * TILE + x;
            let mut energy = 0.;
            for c in 0..3 {
                let p = i + c * N;
                let gx = guide[p - TILE + 1] - guide[p - TILE - 1]
                    + 2. * (guide[p + 1] - guide[p - 1])
                    + guide[p + TILE + 1]
                    - guide[p + TILE - 1];
                let gy = guide[p + TILE - 1] - guide[p - TILE - 1]
                    + 2. * (guide[p + TILE] - guide[p - TILE])
                    + guide[p + TILE + 1]
                    - guide[p - TILE + 1];
                energy += (gx * gx + gy * gy) / 48.;
            }
            let factor = 1. - 0.85 * energy / (energy + floor);
            for c in 0..3 {
                residual[i + c * N] *= factor;
            }
        }
    }
    Ok(residual)
}

struct Segment {
    start: usize,
    len: usize,
    indices: Vec<usize>,
    weights: Vec<f32>,
}
fn segments(size: usize) -> Vec<Segment> {
    let mut pieces = Vec::new();
    let mut start = 0;
    loop {
        let indices = (0..TILE)
            .map(|i| reflect((start + i) as isize - BORDER as isize, size))
            .collect();
        let len = CORE.min(size - start);
        let mut weights = vec![1.; len];
        for j in 0..OVERLAP {
            let fade = ((j as f32 + 0.5) * std::f32::consts::FRAC_PI_2 / OVERLAP as f32)
                .sin()
                .powi(2);
            if start > 0 {
                weights[j] = fade;
            }
            if start + len < size {
                weights[len - OVERLAP + j] = 1. - fade;
            }
        }
        pieces.push(Segment {
            start,
            len,
            indices,
            weights,
        });
        if start + len == size {
            break;
        }
        start += STEP;
    }
    pieces
}

/// Process a camera-sized sRGB image in overlapping tiles at 100% strength.
/// The caller can blend this result with the input to vary strength.
pub fn denoise(rgb: &Rgb16Image, progress: impl Fn(f32)) -> Result<Rgb16Image> {
    let (w, h) = (rgb.width() as usize, rgb.height() as usize);
    ensure!(w > 0 && h > 0, "画像が空です。");
    let mut out = Rgb16Image::new(w as u32, h as u32);
    let mut strip = vec![0f32; 3 * w * h.min(CORE)];
    let mut tile = vec![0.; 3 * N];
    let (rows, cols) = (segments(h), segments(w));
    let mut done = 0;
    let total = rows.len() * cols.len();
    for row in &rows {
        for col in &cols {
            for (y, &sy) in row.indices.iter().enumerate() {
                for (x, &sx) in col.indices.iter().enumerate() {
                    let src = (sy * w + sx) * 3;
                    for c in 0..3 {
                        tile[c * N + y * TILE + x] = rgb.as_raw()[src + c] as f32 / 65535.;
                    }
                }
            }
            let residual = tile_residual(&tile)?;
            for (y, wy) in row.weights.iter().enumerate() {
                for (x, wx) in col.weights.iter().enumerate() {
                    let weight = wy * wx;
                    let i = (y * w + x + col.start) * 3;
                    let j = (y + BORDER) * TILE + x + BORDER;
                    for c in 0..3 {
                        strip[i + c] += residual[j + c * N] * weight;
                    }
                }
            }
            done += 1;
            if done < total {
                progress(done as f32 / total as f32);
            }
        }
        let last = row.start + row.len == h;
        let count = if last { row.len } else { STEP };
        let start = row.start * w * 3;
        let pixels: &mut [u16] = out.as_mut();
        for (i, &r) in strip.iter().take(count * w * 3).enumerate() {
            pixels[start + i] = (rgb.as_raw()[start + i] as f32 - 65535. * r).round() as u16;
        }
        if !last {
            strip.copy_within(STEP * w * 3.., 0);
            strip[OVERLAP * w * 3..].fill(0.);
        }
    }
    progress(1.);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlaps_preserve_every_pixel_once() {
        for size in [1, 2, 15, CORE, CORE + 1, CORE + STEP, CORE + STEP + 1, 8192] {
            let mut coverage = vec![0f32; size];
            for tile in segments(size) {
                assert!(tile.indices.iter().all(|&i| i < size));
                for (i, weight) in tile.weights.iter().enumerate() {
                    assert_eq!(tile.indices[i + BORDER], tile.start + i);
                    coverage[tile.start + i] += weight;
                }
            }
            assert!(coverage.iter().all(|&v| (v - 1.).abs() < 1e-6));
        }
    }
}
