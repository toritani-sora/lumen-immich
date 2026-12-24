//! Changes of the picture's outline after the crop: a crop in perspective,
//! scaling that keeps what matters, and room added around the photo.
use crate::{
    Rgb16Image, brush,
    draw::{self, warp},
    effects::Work,
    fx::{
        self,
        tools::{Map, luma, smooth},
    },
    layers::hex,
    settings::{flag, number},
};
use anyhow::{Result, ensure};
use rayon::prelude::*;
use serde_json::Value;
use std::{
    hash::{Hash, Hasher},
    sync::{Arc, Mutex},
};

const LONG: usize = 560;

/// True when the photo keeps the outline its crop gives it.
pub(crate) fn is_noop(s: &Value) -> bool {
    s["cropQuad"].is_null()
        && {
            let c = &s["contentScale"];
            number(c, "w", 50., 150., 100.) == 100. && number(c, "h", 50., 150., 100.) == 100.
        }
        && margins(s, 1, 1).is_none()
}

/// Check the settings of this module.
pub fn validate(key: &str, v: &Value) -> Result<()> {
    let num = |x: &Value, lo: f64, hi: f64| x.as_f64().is_some_and(|n| (lo..=hi).contains(&n));
    let ok = v.is_null()
        || match key {
            "cropQuad" => v.as_array().is_some_and(|l| {
                l.len() == 4
                    && l.iter().all(|p| {
                        p.as_array()
                            .is_some_and(|p| p.len() == 2 && p.iter().all(|n| num(n, 0., 1.)))
                    })
            }),
            "contentScale" => v.as_object().is_some_and(|o| {
                o.iter().all(|(k, x)| match k.as_str() {
                    "w" | "h" => num(x, 50., 150.),
                    "amount" => num(x, 0., 100.),
                    "skin" => x.is_boolean(),
                    "keep" => x.as_array().is_some_and(|l| l.len() <= 200),
                    _ => false,
                })
            }),
            "canvas" => v.as_object().is_some_and(|o| {
                o.iter().all(|(k, x)| match k.as_str() {
                    "left" | "top" | "right" | "bottom" => num(x, 0., 200.),
                    "color" => x.as_str().and_then(hex).is_some(),
                    "fill" => matches!(x.as_str(), Some("color" | "content" | "ai" | "blur")),
                    _ => false,
                })
            }),
            _ => false,
        };
    ensure!(ok, "切り抜きとキャンバスの設定が無効です。");
    Ok(())
}

/// 遠近法の切り抜き: the four corners become a rectangle.
fn straight(rgb: &Rgb16Image, v: &Value) -> Option<Rgb16Image> {
    let l = v.as_array().filter(|l| l.len() == 4)?;
    let (w, h) = (rgb.width() as f32, rgb.height() as f32);
    let mut q = [[0.; 2]; 4];
    for (q, p) in q.iter_mut().zip(l) {
        *q = [
            p[0].as_f64()?.clamp(0., 1.) as f32 * w,
            p[1].as_f64()?.clamp(0., 1.) as f32 * h,
        ];
    }
    let len = |a: usize, b: usize| (q[a][0] - q[b][0]).hypot(q[a][1] - q[b][1]);
    let (wide, tall) = (
        ((len(0, 1) + len(3, 2)) / 2.).round().max(8.),
        ((len(0, 3) + len(1, 2)) / 2.).round().max(8.),
    );
    let to = warp::square_to(q)?;
    let (ow, oh) = (wide as usize, tall as usize);
    let mut out = Rgb16Image::new(ow as u32, oh as u32);
    out.as_mut()
        .par_chunks_mut(ow * 3)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, c) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let (u, v) = ((x as f32 + 0.5) / wide, (y as f32 + 0.5) / tall);
                let (sx, sy) = warp::project(&to, u, v);
                *c = fine(rgb, sx, sy);
            }
        });
    Some(out)
}

/// The colour at a point, bicubic; the edge continues outside.
fn fine(img: &Rgb16Image, x: f32, y: f32) -> [u16; 3] {
    let (w, h) = (img.width() as i64, img.height() as i64);
    let raw = img.as_raw();
    let (x, y) = (x - 0.5, y - 0.5);
    let (fx, fy) = (x.floor(), y.floor());
    let k = |t: f32| {
        let (t2, t3) = (t * t, t * t * t);
        [
            -0.5 * t + t2 - 0.5 * t3,
            1. - 2.5 * t2 + 1.5 * t3,
            0.5 * t + 2. * t2 - 1.5 * t3,
            -0.5 * t2 + 0.5 * t3,
        ]
    };
    let (kx, ky) = (k(x - fx), k(y - fy));
    let mut out = [0f32; 3];
    for (j, wy) in ky.iter().enumerate() {
        let v = (fy as i64 + j as i64 - 1).clamp(0, h - 1);
        for (i, wx) in kx.iter().enumerate() {
            let u = (fx as i64 + i as i64 - 1).clamp(0, w - 1);
            let at = ((v * w + u) * 3) as usize;
            for c in 0..3 {
                out[c] += f32::from(raw[at + c]) * wx * wy;
            }
        }
    }
    out.map(|v| v.round().clamp(0., 65535.) as u16)
}

/// How much of the picture each place takes up: 1 as it was, less where it
/// is squeezed, more where it is stretched.
struct Spread {
    w: usize,
    h: usize,
    /// For every row the places on the old picture (0..1) of `w + 1` evenly
    /// spaced places on the new one.
    from: Vec<f32>,
}
type Kept = Mutex<Vec<(u64, Arc<Spread>)>>;
static KEPT: Kept = Mutex::new(Vec::new());

/// Remove (or double) the paths from top to bottom that are least missed,
/// and turn them into a smooth stretch of each row.
fn seams(energy: &Map, ratio: f32, amount: f32) -> Spread {
    let (w, h) = (energy.w, energy.h);
    let n = (((ratio - 1.).abs() * w as f32).round() as usize).min(w * 6 / 10);
    let mut gone = vec![false; w * h];
    // The columns still there in every row, packed to the left.
    let mut cols: Vec<u32> = (0..h).flat_map(|_| 0..w as u32).collect();
    let mut e = energy.v.clone();
    let mut sum = vec![0f32; w * h];
    let mut wide = w;
    for _ in 0..n {
        sum[..wide].copy_from_slice(&e[..wide]);
        for y in 1..h {
            let (above, row) = sum.split_at_mut(y * w);
            let above = &above[(y - 1) * w..(y - 1) * w + wide];
            let own = &e[y * w..y * w + wide];
            for x in 0..wide {
                let mut low = above[x];
                if x > 0 {
                    low = low.min(above[x - 1]);
                }
                if x + 1 < wide {
                    low = low.min(above[x + 1]);
                }
                row[x] = own[x] + low;
            }
        }
        let last = &sum[(h - 1) * w..(h - 1) * w + wide];
        let mut x = (0..wide)
            .min_by(|a, b| last[*a].total_cmp(&last[*b]))
            .unwrap_or(0);
        for y in (0..h).rev() {
            let at = y * w;
            gone[at + cols[at + x] as usize] = true;
            cols.copy_within(at + x + 1..at + wide, at + x);
            e.copy_within(at + x + 1..at + wide, at + x);
            if y > 0 {
                let above = &sum[(y - 1) * w..(y - 1) * w + wide];
                let lo = x.saturating_sub(1);
                let hi = (x + 1).min(wide - 1);
                x = (lo..=hi)
                    .min_by(|a, b| above[*a].total_cmp(&above[*b]))
                    .unwrap_or(x);
            }
        }
        wide -= 1;
        if wide < 4 {
            break;
        }
    }
    let less = if ratio < 1. { -1. } else { 1. };
    let part = Map {
        w,
        h,
        v: gone
            .iter()
            .map(|g| {
                let own = 1. + if *g { less } else { 0. };
                own * amount + ratio * (1. - amount)
            })
            .collect(),
    }
    .blur(2.2);
    let mut from = vec![0.; (w + 1) * h];
    from.par_chunks_mut(w + 1).enumerate().for_each(|(y, out)| {
        let row = &part.v[y * w..(y + 1) * w];
        let all: f32 = row.iter().map(|v| v.max(0.02)).sum();
        let (mut x, mut done) = (0, 0.);
        for (i, o) in out.iter_mut().enumerate() {
            let goal = all * i as f32 / w as f32;
            while x < w - 1 && done + row[x].max(0.02) < goal {
                done += row[x].max(0.02);
                x += 1;
            }
            let t = ((goal - done) / row[x].max(0.02)).clamp(0., 1.);
            *o = (x as f32 + t) / w as f32;
        }
    });
    Spread { w, h, from }
}

/// Scale one side, leaving calm areas to give way first.
fn scaled(rgb: &Rgb16Image, keep: &Map, ratio: f32, upright: bool, v: &Value) -> (Rgb16Image, Map) {
    let (w, h) = (rgb.width() as usize, rgb.height() as usize);
    let amount = number(v, "amount", 0., 100., 100.) as f32 / 100.;
    let skin = flag(v, "skin");
    let raw = rgb.as_raw();
    // A small picture, lying on its side when the height changes.
    let (sw, sh) = (keep.w, keep.h);
    let small: Vec<[f32; 3]> = (0..sw * sh)
        .into_par_iter()
        .map(|i| {
            let range = |k: usize, n: usize, all: usize| {
                let a = k * all / n;
                (a, ((k + 1) * all / n).max(a + 1))
            };
            let ((x0, x1), (y0, y1)) = (range(i % sw, sw, w), range(i / sw, sh, h));
            let (dx, dy) = (((x1 - x0) / 4).max(1), ((y1 - y0) / 4).max(1));
            let (mut sum, mut n) = ([0f32; 3], 0.);
            for y in (y0..y1).step_by(dy) {
                for x in (x0..x1).step_by(dx) {
                    for c in 0..3 {
                        sum[c] += f32::from(raw[(y * w + x) * 3 + c]);
                    }
                    n += 1.;
                }
            }
            sum.map(|v| v / n / 65535.)
        })
        .collect();
    let key = {
        let mut s = std::collections::hash_map::DefaultHasher::new();
        for c in small.iter().step_by(7) {
            c.map(f32::to_bits).hash(&mut s);
        }
        for k in &keep.v {
            k.to_bits().hash(&mut s);
        }
        (sw, sh, ratio.to_bits(), upright, amount.to_bits(), skin).hash(&mut s);
        s.finish()
    };
    let kept = KEPT
        .lock()
        .unwrap()
        .iter()
        .find(|k| k.0 == key)
        .map(|k| k.1.clone());
    let spread = kept.unwrap_or_else(|| {
        let at = |x: usize, y: usize| if upright { x * sw + y } else { y * sw + x };
        let (a, b) = if upright { (sh, sw) } else { (sw, sh) };
        let light = Map {
            w: a,
            h: b,
            v: (0..a * b)
                .map(|i| luma(small[at(i % a, i / a)]).sqrt())
                .collect(),
        };
        let mut energy = light.edges(0.6);
        for (i, e) in energy.v.iter_mut().enumerate() {
            let j = at(i % a, i / a);
            *e += 0.004 + keep.v[j] * 8.;
            if skin {
                *e += smooth(0.3, 0.8, fx::skin_of(small[j])) * 1.5;
            }
        }
        let out = Arc::new(seams(&energy, ratio, amount));
        let mut kept = KEPT.lock().unwrap();
        kept.push((key, out.clone()));
        if kept.len() > 6 {
            kept.remove(0);
        }
        out
    });
    // Where a place of the new picture lies on the old, in parts of the side.
    let from = |along: f32, across: f32| {
        let y = (across * spread.h as f32 - 0.5).clamp(0., spread.h as f32 - 1.);
        let x = (along * spread.w as f32).clamp(0., spread.w as f32);
        let (x0, y0) = ((x as usize).min(spread.w - 1), y as usize);
        let y1 = (y0 + 1).min(spread.h - 1);
        let (tx, ty) = (x - x0 as f32, y - y0 as f32);
        let row = |y: usize| {
            let r = &spread.from[y * (spread.w + 1)..];
            r[x0] + (r[x0 + 1] - r[x0]) * tx
        };
        row(y0) * (1. - ty) + row(y1) * ty
    };
    let (ow, oh) = if upright {
        (w, ((h as f32 * ratio).round() as usize).max(4))
    } else {
        (((w as f32 * ratio).round() as usize).max(4), h)
    };
    let mut out = Rgb16Image::new(ow as u32, oh as u32);
    out.as_mut()
        .par_chunks_mut(ow * 3)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, c) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let (u, v) = ((x as f32 + 0.5) / ow as f32, (y as f32 + 0.5) / oh as f32);
                let (sx, sy) = if upright {
                    (u, from(v, u))
                } else {
                    (from(u, v), v)
                };
                *c = fine(rgb, sx * w as f32, sy * h as f32);
            }
        });
    let moved = keep.make(|x, y| {
        let (u, v) = (x / sw as f32, y / sh as f32);
        let (sx, sy) = if upright {
            (u, from(v, u))
        } else {
            (from(u, v), v)
        };
        keep.at(sx * sw as f32, sy * sh as f32)
    });
    (out, moved)
}

/// The room around the photo in pixels: left, top, right, bottom.
fn margins(s: &Value, w: u32, h: u32) -> Option<[u32; 4]> {
    let c = &s["canvas"];
    let n =
        |k: &str, side: u32| (number(c, k, 0., 200., 0.) / 100. * f64::from(side)).ceil() as u32;
    let m = [n("left", w), n("top", h), n("right", w), n("bottom", h)];
    m.iter().any(|v| *v > 0).then_some(m)
}

pub(crate) fn apply(mut rgb: Rgb16Image, s: &Value) -> Result<Rgb16Image> {
    if let Some(flat) = straight(&rgb, &s["cropQuad"]) {
        rgb = flat;
    }
    let c = &s["contentScale"];
    let ratio = |k| number(c, k, 50., 150., 100.) as f32 / 100.;
    if ratio("w") != 1. || ratio("h") != 1. {
        let (w, h) = (rgb.width() as usize, rgb.height() as usize);
        let long = w.max(h) as f32;
        let n = |v: usize| ((v as f32 / long * LONG as f32).round() as usize).clamp(8, LONG);
        let (sw, sh) = (n(w), n(h));
        let painted = brush::paint(sw, sh, &c["keep"])?;
        let mut keep = Map {
            w: sw,
            h: sh,
            v: painted.into_iter().map(|v| f32::from(v) / 255.).collect(),
        };
        for (k, upright) in [("w", false), ("h", true)] {
            if ratio(k) != 1. {
                (rgb, keep) = scaled(&rgb, &keep, ratio(k), upright, c);
            }
        }
    }
    let (w, h) = rgb.dimensions();
    let Some([l, t, r, b]) = margins(s, w, h) else {
        return Ok(rgb);
    };
    let (ow, oh) = (w + l + r, h + t + b);
    let c = &s["canvas"];
    let ink = c["color"].as_str().and_then(hex).unwrap_or([65535.; 3]);
    let mut out = Rgb16Image::from_pixel(ow, oh, image::Rgb(ink.map(|v| v as u16)));
    if c["fill"] == "blur" {
        // The photo itself, large and out of focus, behind the photo.
        let k = (ow as f32 / w as f32).max(oh as f32 / h as f32);
        let pic = fx::frame(&rgb);
        let soft = pic.blur(w.max(h) as f32 * 0.03);
        out.as_mut()
            .par_chunks_mut(ow as usize * 3)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, c) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                    let u = (x as f32 + 0.5 - ow as f32 / 2.) / k + w as f32 / 2.;
                    let v = (y as f32 + 0.5 - oh as f32 / 2.) / k + h as f32 / 2.;
                    *c = soft.at(u, v).map(|v| (v * 65535. * 0.85) as u16);
                }
            });
    }
    image::imageops::replace(&mut out, &rgb, i64::from(l), i64::from(t));
    if matches!(c["fill"].as_str(), Some("content" | "ai")) {
        let hole = |i: usize| {
            let (x, y) = (i as u32 % ow, i as u32 / ow);
            x < l || y < t || x >= l + w || y >= t + h
        };
        if c["fill"] == "ai" {
            let mask: Vec<u8> = (0..(ow * oh) as usize)
                .map(|i| u8::from(hole(i)) * 255)
                .collect();
            // The model works on what is there: begin with a likely colour.
            for (x, y, p) in out.enumerate_pixels_mut() {
                if hole((y * ow + x) as usize) {
                    *p = *rgb.get_pixel(
                        x.saturating_sub(l).min(w - 1),
                        y.saturating_sub(t).min(h - 1),
                    );
                }
            }
            return lumen_ai::remove(&out, &mask);
        }
        let pic = fx::frame(&out);
        let gone: Vec<bool> = (0..(ow * oh) as usize).map(hole).collect();
        let done = draw::complete(&pic, &gone);
        out.as_mut()
            .par_chunks_exact_mut(3)
            .zip(&done.px)
            .zip(&gone)
            .for_each(|((p, c), g)| {
                if *g {
                    p.copy_from_slice(&c.map(|v| (v * 65535.).round() as u16));
                }
            });
    }
    Ok(out)
}

/// Give the plain colour of the room around the photo back after the tones
/// have been changed.
pub(crate) fn repaint(img: &mut Work, s: &Value) {
    let c = &s["canvas"];
    if !matches!(c["fill"].as_str(), None | Some("color")) {
        return;
    }
    let part = |k: &str| number(c, k, 0., 200., 0.) / 100.;
    let (l, t, r, b) = (part("left"), part("top"), part("right"), part("bottom"));
    if l + t + r + b <= 0. {
        return;
    }
    let ink = c["color"].as_str().and_then(hex).unwrap_or([65535.; 3]);
    let (w, h) = (img.width() as usize, img.height() as usize);
    // The photo's own size follows from the whole.
    let edge = |n: usize, a: f64, b: f64| {
        let own = n as f64 / (1. + a + b);
        (
            (own * a - 1e-6).ceil().max(0.) as usize,
            n - ((own * b - 1e-6).ceil().max(0.) as usize).min(n),
        )
    };
    let ((x0, x1), (y0, y1)) = (edge(w, l, r), edge(h, t, b));
    img.as_mut()
        .par_chunks_mut(w * 3)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, p) in row.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                if y < y0 || y >= y1 || x < x0 || x >= x1 {
                    *p = ink;
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn photo(w: u32, h: u32) -> Rgb16Image {
        // A calm sky with one busy square on the left.
        Rgb16Image::from_fn(w, h, |x, y| {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let busy = (0.1..0.35).contains(&u) && (0.3..0.7).contains(&v);
            let c = if busy && ((u * 60.) as i32 + (v * 40.) as i32) % 2 == 0 {
                60000.
            } else if busy {
                5000.
            } else {
                26000. + 4000. * v
            };
            image::Rgb([c as u16, (c * 0.9) as u16, 30000])
        })
    }
    fn busy(img: &Rgb16Image) -> f32 {
        // How wide the busy square is in its middle row.
        let y = img.height() / 2;
        let hits: Vec<u32> = (0..img.width())
            .filter(|x| !(20000..40000).contains(&img.get_pixel(*x, y).0[0]))
            .collect();
        (hits[hits.len() - 1] - hits[0]) as f32
    }

    #[test]
    fn scaling_spares_what_is_busy() {
        let img = photo(400, 240);
        let own = busy(&img);
        for (ratio, w) in [(70, 280), (130, 520)] {
            let s = json!({"contentScale": {"w": ratio}});
            let out = apply(img.clone(), &s).unwrap();
            assert_eq!(out.dimensions(), (w, 240));
            let k = busy(&out) / own;
            assert!((0.86..1.14).contains(&k), "{ratio}: {k}");
        }
        let s = json!({"contentScale": {"h": 80, "amount": 0}});
        let out = apply(img, &s).unwrap();
        assert_eq!(out.dimensions(), (400, 192));
    }

    #[test]
    fn a_leaning_frame_becomes_a_rectangle() {
        let img = photo(300, 200);
        let s = json!({"cropQuad": [[0.2, 0.1], [0.8, 0.2], [0.8, 0.8], [0.2, 0.9]]});
        validate("cropQuad", &s["cropQuad"]).unwrap();
        let out = apply(img, &s).unwrap();
        assert_eq!(out.dimensions(), (181, 140));
    }

    #[test]
    fn room_is_added_around_the_photo() {
        for fill in ["color", "blur", "content"] {
            let s = json!({"canvas": {"left": 10, "right": 10, "bottom": 30, "color": "#ff0000",
                "fill": fill}});
            assert!(!is_noop(&s));
            let img = photo(200, 100);
            let out = apply(img.clone(), &s).unwrap();
            assert_eq!(out.dimensions(), (240, 130), "{fill}");
            assert_eq!(out.get_pixel(20, 0), img.get_pixel(0, 0));
            assert_eq!(
                out.get_pixel(3, 3).0 == [65535, 0, 0],
                fill == "color",
                "{fill}"
            );
        }
        let s = json!({"canvas": {"top": 20, "color": "#808080"}});
        let mut img = Work::new(100, 120);
        repaint(&mut img, &s);
        assert_eq!(img.get_pixel(5, 19).0, [128. * 257.; 3]);
        assert_eq!(img.get_pixel(5, 20).0, [0.; 3]);
    }
}
