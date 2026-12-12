use crate::{
    pixels::{planar, reflect, sample, Axis},
    Rgb16Image, REMOVAL,
};
use anyhow::{ensure, Result};

const SIDE: usize = 512;
const N: usize = SIDE * SIDE;

#[derive(Copy, Clone)]
struct Rect {
    x: usize,
    y: usize,
    right: usize,
    bottom: usize,
}
impl Rect {
    fn point(x: usize, y: usize) -> Self {
        Self {
            x,
            y,
            right: x + 1,
            bottom: y + 1,
        }
    }
    fn include(&mut self, other: Rect) {
        self.x = self.x.min(other.x);
        self.y = self.y.min(other.y);
        self.right = self.right.max(other.right);
        self.bottom = self.bottom.max(other.bottom);
    }
}

/// Connected components of occupied cells keep distant objects separate.
/// The rectangles retain full-pixel coordinates even for a single speck.
fn groups(mask: &[u8], w: usize, h: usize) -> Result<Vec<Rect>> {
    let cell = w.max(h).div_ceil(112).max(12);
    let (cols, rows) = (w.div_ceil(cell), h.div_ceil(cell));
    let mut grid: Vec<Option<Rect>> = vec![None; cols * rows];
    let mut count = 0;
    for (i, &v) in mask.iter().enumerate() {
        if v == 0 {
            continue;
        }
        count += 1;
        let (x, y) = (i % w, i / w);
        let p = Rect::point(x, y);
        grid[(y / cell) * cols + x / cell]
            .get_or_insert(p)
            .include(p);
    }
    ensure!(
        count != mask.len(),
        "消したいものだけを選択し、背景を残してください。"
    );
    let mut rects = Vec::new();
    for start in 0..grid.len() {
        let Some(mut rect) = grid[start].take() else {
            continue;
        };
        let mut stack = vec![start];
        while let Some(index) = stack.pop() {
            let (x, y) = (index % cols, index / cols);
            for row in y.saturating_sub(1)..=(y + 1).min(rows - 1) {
                for col in x.saturating_sub(1)..=(x + 1).min(cols - 1) {
                    let neighbor = row * cols + col;
                    if let Some(found) = grid[neighbor].take() {
                        rect.include(found);
                        stack.push(neighbor);
                    }
                }
            }
        }
        rects.push(rect);
    }
    if rects.len() > 12 {
        let mut whole = rects[0];
        for rect in rects.drain(..) {
            whole.include(rect);
        }
        rects.push(whole);
    }
    Ok(rects)
}

fn fill(rgb: &Rgb16Image, mask: &[u8], out: &mut Rgb16Image, r: Rect) -> Result<()> {
    let (w, h) = (rgb.width() as usize, rgb.height() as usize);
    let (dx, dy) = (r.right - r.x, r.bottom - r.y);
    let side = (dx.max(dy) * 24 / 10).max(256);
    let left =
        r.x.saturating_sub((side - dx).div_ceil(2))
            .min(w.saturating_sub(side));
    let top =
        r.y.saturating_sub((side - dy).div_ceil(2))
            .min(h.saturating_sub(side));
    let (cw, ch) = (side.min(w), side.min(h));
    let touches_edge = r.x == 0 || r.y == 0 || r.right == w || r.bottom == h;
    let ratio = if touches_edge { 416. } else { 512. } / cw.max(ch) as f32;
    let sw = ((cw as f32 * ratio).round() as usize).max(1);
    let sh = ((ch as f32 * ratio).round() as usize).max(1);
    let (px, py) = ((SIDE - sw) / 2, (SIDE - sh) / 2);
    let crop =
        image::imageops::crop_imm(rgb, left as u32, top as u32, cw as u32, ch as u32).to_image();
    let scaled = planar(&crop, sw, sh);
    // Rasterize the original selection by coverage, keeping fine brush marks
    // even when several source pixels fit into a single inference pixel.
    let mut paint = vec![false; sw * sh];
    for y in 0..ch {
        for x in 0..cw {
            if mask[(top + y) * w + left + x] != 0 {
                for j in y * sh / ch..((y + 1) * sh).div_ceil(ch) {
                    paint[j * sw + x * sw / cw..j * sw + ((x + 1) * sw).div_ceil(cw)].fill(true);
                }
            }
        }
    }
    let mut input = vec![0.; 3 * N];
    let mut selected = vec![0.; N];
    for y in 0..SIDE {
        let sy = reflect(y as isize - py as isize, sh);
        for x in 0..SIDE {
            let sx = reflect(x as isize - px as isize, sw);
            let src = sy * sw + sx;
            for c in 0..3 {
                input[y * SIDE + x + c * N] = scaled[src + c * sw * sh];
            }
            if paint[src] {
                // Hide antialiased edges from the model only. The output
                // write mask below is never dilated.
                for row in y.saturating_sub(2)..(y + 3).min(SIDE) {
                    selected[row * SIDE + x.saturating_sub(2)..row * SIDE + (x + 3).min(SIDE)]
                        .fill(1.);
                }
            }
        }
    }
    let patch = REMOVAL.predict(&input, SIDE, SIDE, Some(&selected))?;
    ensure!(patch.len() == 3 * N, "LaMa 出力のサイズが無効です。");
    let dst: &mut [u16] = out.as_mut();
    for y in r.y..r.bottom {
        let iy = Axis::new(
            ((y - top) as f32 + 0.5) * sh as f32 / ch as f32 + py as f32 - 0.5,
            SIDE,
        );
        for x in r.x..r.right {
            let i = y * w + x;
            if mask[i] == 0 {
                continue;
            }
            let ix = Axis::new(
                ((x - left) as f32 + 0.5) * sw as f32 / cw as f32 + px as f32 - 0.5,
                SIDE,
            );
            for c in 0..3 {
                dst[i * 3 + c] = (sample(&patch[c * N..], SIDE, ix, iy) * 257.).round() as u16;
            }
        }
    }
    Ok(())
}

/// Only nonzero mask pixels may change. Colour values elsewhere are copied
/// from the original at their exact 16-bit values.
pub fn remove(rgb: &Rgb16Image, mask: &[u8]) -> Result<Rgb16Image> {
    let (w, h) = (rgb.width() as usize, rgb.height() as usize);
    ensure!(
        w > 0 && h > 0 && mask.len() == w * h,
        "マスクのサイズが画像と一致しません。"
    );
    let rects = groups(mask, w, h)?;
    let mut out = rgb.clone();
    for rect in rects {
        fill(rgb, mask, &mut out, rect)?;
    }
    Ok(out)
}
