//! Small browser-side Rust module for live measurements. Reuses one RGBA
//! frame until the next resize, no dependencies on JS allocation helpers.
use std::cell::RefCell;

#[path = "../engine/src/tone_curve.rs"]
mod tone_curve;

thread_local! {
    static FRAME: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static BINS: RefCell<[u32;768]> = const { RefCell::new([0;768]) };
    static VECTOR: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static CURVE: RefCell<[tone_curve::Knot; tone_curve::MAX_KNOTS]> =
        const { RefCell::new([[0.0; 3]; tone_curve::MAX_KNOTS]) };
}

/// Separate storage keeps a curve drag from overwriting the live histogram frame.
#[unsafe(no_mangle)]
pub extern "C" fn curve_points() -> *mut tone_curve::Knot {
    CURVE.with_borrow_mut(|points| points.as_mut_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn curve_fit(count: usize) -> usize {
    CURVE.with_borrow_mut(|points| {
        tone_curve::fit(&mut points[..count.min(tone_curve::MAX_KNOTS)]).len()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn prepare(size: usize) -> *mut u8 {
    FRAME.with_borrow_mut(|v| {
        if size > 64 * 1024 * 1024 {
            return std::ptr::null_mut();
        }
        v.resize(size, 0);
        v.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn histogram() -> *const u32 {
    BINS.with_borrow_mut(|bins| {
        bins.fill(0);
        FRAME.with_borrow(|rgba| {
            for px in rgba.chunks_exact(4) {
                bins[px[0] as usize] += 1;
                bins[256 + px[1] as usize] += 1;
                bins[512 + px[2] as usize] += 1;
            }
        });
        bins.as_ptr()
    })
}

/// Preview-referred scopes. RGB parade, luma waveform, Y'CbCr vectorscope and RGB overlay.
/// The image is normalized to 768 columns, 256 rows. No full photo crosses the WASM boundary.
#[unsafe(no_mangle)]
pub extern "C" fn color_scope(width: usize, mode: u32) -> *const u8 {
    if width == 0 || width > 16384 || mode > 3 {
        return std::ptr::null();
    }
    VECTOR.with_borrow_mut(|pixels| {
        let w = if mode == 2 { 256 } else { 768 };
        pixels.resize(w * 256 * 4, 0);
        pixels.fill(0);
        FRAME.with_borrow(|rgba| {
            for (i, p) in rgba.chunks_exact(4).enumerate() {
                let x = i % width;
                if mode == 0 || mode == 3 {
                    for (c, &value) in p[..3].iter().enumerate() {
                        let col = if mode == 0 {
                            c * 256 + x * 256 / width
                        } else {
                            x * w / width
                        };
                        let idx = ((255 - value as usize) * w + col) * 4;
                        pixels[idx + c] = 255;
                        pixels[idx + 3] = pixels[idx + 3].saturating_add(42);
                    }
                } else {
                    let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
                    let y = r * 0.2126 + g * 0.7152 + b * 0.0722;
                    let (col, row) = if mode == 2 {
                        (
                            (127.5 + (b - y) / 1.8556).round().clamp(0., 255.) as usize,
                            (127.5 - (r - y) / 1.5748).round().clamp(0., 255.) as usize,
                        )
                    } else {
                        (x * w / width, 255 - y.round().clamp(0., 255.) as usize)
                    };
                    let idx = (row * w + col) * 4;
                    for c in 0..3 {
                        pixels[idx + c] = if mode == 2 {
                            p[c].saturating_add(45)
                        } else {
                            225
                        };
                    }
                    pixels[idx + 3] = pixels[idx + 3].saturating_add(44);
                }
            }
        });
        pixels.as_ptr()
    })
}

#[test]
fn parade_and_luma_place_black_white_and_primaries() {
    FRAME.with_borrow_mut(|v| *v = vec![0, 0, 0, 255, 255, 255, 255, 255, 255, 0, 0, 255]);
    assert!(color_scope(0, 1).is_null());
    color_scope(3, 0);
    VECTOR.with_borrow(|p| {
        assert!(p[255 * 768 * 4 + 3] > 0);
        assert_eq!(p[4 * 170], 255);
        assert_eq!(p[4 * (256 + 85) + 1], 255);
    });
    color_scope(3, 1);
    VECTOR.with_borrow(|p| {
        assert!(p[4 * 256 + 3] > 0);
        assert!(p[4 * (201 * 768 + 512) + 3] > 0);
    });
    color_scope(3, 2);
    VECTOR.with_borrow(|p| assert_eq!(p.len(), 256 * 256 * 4));
}

/// BT.601 chrominance vectors. Accumulate the actual RGB contribution rather
/// than sweeping hue angles so that clusters from the image stay visible.
#[unsafe(no_mangle)]
pub extern "C" fn vectorscope() -> *const u8 {
    VECTOR.with_borrow_mut(|pixels| {
        pixels.resize(512 * 160 * 4, 0);
        pixels.fill(0);
        FRAME.with_borrow(|rgba| {
            for px in rgba.chunks_exact(4) {
                let r = px[0] as f32;
                let g = px[1] as f32;
                let b = px[2] as f32;
                let y = r * 0.299 + g * 0.587 + b * 0.114;
                let col = (256. + 0.3386 * (b - y)).round() as usize;
                let row = (80. - 0.428 * (r - y)).round().clamp(0., 159.) as usize;
                let i = (row * 512 + col) * 4;
                for k in 0..3 {
                    pixels[i + k] = pixels[i + k].max(px[k].saturating_add(20))
                }
                pixels[i + 3] = pixels[i + 3].saturating_add(45);
            }
        });
        pixels.as_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn clipping(shadows: u32, highlights: u32) {
    FRAME.with_borrow_mut(|rgba| {
        for px in rgba.chunks_exact_mut(4) {
            let peak = px[0].max(px[1]).max(px[2]);
            if highlights != 0 && peak >= 254 {
                px.copy_from_slice(&[255, 25, 25, 255])
            } else if shadows != 0 && peak <= 3 {
                px.copy_from_slice(&[10, 80, 255, 255])
            } else {
                px[3] = 0
            }
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn neutral(width: usize, x: i32, y: i32) -> u32 {
    let mut r = 0.;
    let mut g = 0.;
    let mut b = 0.;
    let mut n = 0.;
    if width == 0 {
        return 0;
    }
    FRAME.with_borrow(|rgba| {
        for (i, px) in rgba.chunks_exact(4).enumerate() {
            if x >= 0 && ((i % width) as i32 - x).abs() > 3 {
                continue;
            }
            if y >= 0 && ((i / width) as i32 - y).abs() > 3 {
                continue;
            }
            r += px[0] as f64;
            g += px[1] as f64;
            b += px[2] as f64;
            n += 1.;
        }
    });
    if n == 0. {
        return 0;
    }
    let temp = ((b - r) / n * 0.85).round().clamp(-100., 100.) as i32;
    let tint = ((g - (r + b) * 0.5) / n * 1.2).round().clamp(-100., 100.) as i32;
    ((temp + 100) as u32) << 8 | (tint + 100) as u32
}

#[test]
fn scores_balance_and_clipping() {
    prepare(8);
    FRAME.with_borrow_mut(|v| v.copy_from_slice(&[0, 0, 0, 255, 100, 100, 255, 255]));
    histogram();
    BINS.with_borrow(|v| assert_eq!(v[767], 1));
    assert!(neutral(2, -1, -1) >> 8 > 100);
    clipping(1, 0);
    FRAME.with_borrow(|v| assert_eq!(&v[..4], &[10, 80, 255, 255]));
}

/// Focus peaking. A central gradient detects contrast, and its ratio to the
/// gradient spanning four pixels rejects gradual changes in illumination.
/// The luminance scratch buffer is independent of the output mask.
#[unsafe(no_mangle)]
pub extern "C" fn peaking(width: usize, threshold: u32) -> u32 {
    FRAME.with_borrow_mut(|rgba| {
        let count = rgba.len() / 4;
        if width < 5 || count / width < 5 || !count.is_multiple_of(width) {
            rgba.fill(0);
            return 0;
        }
        let height = count / width;
        let y: Vec<u8> = rgba
            .chunks_exact(4)
            .map(|p| {
                ((54 * u32::from(p[0]) + 183 * u32::from(p[1]) + 19 * u32::from(p[2])) >> 8) as u8
            })
            .collect();
        rgba.fill(0);
        let mut hits = 0;
        let limit = threshold.clamp(8, 180);
        for row in 2..height - 2 {
            for col in 2..width - 2 {
                let i = row * width + col;
                let diff = |step: usize| u32::from(y[i + step].abs_diff(y[i - step]));
                let fine = diff(1) + diff(width);
                if fine < limit {
                    continue;
                }
                let coarse = diff(2) + diff(2 * width);
                if fine * 4 < coarse * 3 {
                    continue;
                }
                // Exclude single-pixel specks by requiring adjacent support.
                let neighbors = |a: usize, b: usize| u32::from(y[a].abs_diff(y[b]));
                let support = neighbors(i - width - 1, i - width + 1)
                    + neighbors(i + width - 1, i + width + 1)
                    + neighbors(i - width - 1, i + width - 1)
                    + neighbors(i - width + 1, i + width + 1);
                if support < limit {
                    continue;
                }
                let opacity = (110 + fine - limit).min(235) as u8;
                rgba[i * 4..i * 4 + 4].copy_from_slice(&[39, 255, 143, opacity]);
                hits += 1;
            }
        }
        hits
    })
}
#[test]
fn peaking_finds_an_edge_not_a_ramp_or_isolated_noise() {
    for scene in 0..3 {
        prepare(16 * 12 * 4);
        FRAME.with_borrow_mut(|buf| {
            for (i, px) in buf.chunks_exact_mut(4).enumerate() {
                let v = match scene {
                    0 => {
                        if i % 16 < 8 {
                            12
                        } else {
                            218
                        }
                    }
                    1 => (i % 16 * 14) as u8,
                    _ => {
                        if i == 88 {
                            230
                        } else {
                            42
                        }
                    }
                };
                px.copy_from_slice(&[v, v, v, 255]);
            }
        });
        assert_eq!(peaking(16, 20), if scene == 0 { 16 } else { 0 });
        FRAME.with_borrow(|buf| assert!(buf[..16 * 2 * 4].iter().all(|v| *v == 0)));
    }
    assert_eq!(peaking(0, 20), 0);
}

thread_local! {
    static PAIRS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}
/// Each input row is kind, capture second, filename (UTF-8, tab-separated).
/// A 1-based index maps to a partner. Zero means no unambiguous match.
/// A repeated stem in a different year/day must never form a pair.
#[unsafe(no_mangle)]
pub extern "C" fn pair_indices() -> *const u32 {
    use std::collections::BTreeMap;
    FRAME.with_borrow(|input| {
        PAIRS.with_borrow_mut(|out| {
            out.clear();
            let Ok(rows) = std::str::from_utf8(input) else {
                return std::ptr::null();
            };
            let mut slots = BTreeMap::new();
            for line in rows.lines() {
                let i = out.len() as u32 + 1;
                out.push(0);
                let mut fields = line.splitn(3, '\t');
                let (Some(kind), Some(stamp), Some(name)) =
                    (fields.next(), fields.next(), fields.next())
                else {
                    continue;
                };
                let Ok(second) = stamp.parse::<i64>() else {
                    continue;
                };
                let Some((stem, ext)) = name.rsplit_once('.') else {
                    continue;
                };
                if second <= 0 || stem.is_empty() || ext.is_empty() {
                    continue;
                }
                let side = match kind {
                    "r" => 0,
                    "j" if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") => 1,
                    _ => continue,
                };
                let pair = slots
                    .entry((second, stem.to_lowercase()))
                    .or_insert([0u32; 2]);
                pair[side] = if pair[side] == 0 { i } else { u32::MAX };
            }
            for [raw, jpg] in slots.into_values() {
                if raw.min(jpg) > 0 && raw.max(jpg) < u32::MAX {
                    out[(raw - 1) as usize] = jpg;
                    out[(jpg - 1) as usize] = raw;
                }
            }
            out.as_ptr()
        })
    })
}

#[test]
fn raw_pairs_require_unique_name_and_timestamp() {
    let rows = "r\t500\t写真.201.NEF\nj\t500\t写真.201.JpEg\nr\t1\tIMG.NEF\nj\t2\tIMG.JPG\nr\t3\tA.CR2\nr\t3\tA.NEF\nj\t3\ta.jpg\nj\t0\tb.jpg\nr\t0\tb.raw\nj\t4\ta.png\nr\t4\ta.cr3\n";
    FRAME.with_borrow_mut(|v| *v = rows.as_bytes().to_vec());
    pair_indices();
    PAIRS.with_borrow(|v| assert_eq!(v.as_slice(), [2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
}
