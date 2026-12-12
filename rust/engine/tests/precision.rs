//! The float pipeline keeps the levels that 16-bit rounding between stages lost.
use anyhow::Result;
use image::Rgb;
use lumen_engine::{Rgb16Image, apply, apply_precise, dither8, quantize16};
use serde_json::json;
use std::collections::HashSet;

/// A 14-bit ramp (16,384 levels), like a RAW gradient, in 16-bit units.
fn ramp() -> Rgb16Image {
    Rgb16Image::from_fn(128, 128, |x, y| Rgb([((x + 128 * y) * 4) as u16; 3]))
}

#[test]
fn darken_then_recover_keeps_levels() -> Result<()> {
    // Master curve to 1/8, then each channel back up by 8: a strong round trip
    // that previously rounded to 16 bits after the master curve.
    let down = json!([[0, 0], [1, 0.125]]);
    let up = json!([[0, 0], [0.125, 1]]);
    let settings = json!({"curve":down,"redCurve":up,"greenCurve":up,"blueCurve":up});
    let input = ramp();
    let precise = apply_precise(input.clone(), &settings, -1)?;
    let distinct: HashSet<u32> = precise.pixels().map(|p| p.0[0].to_bits()).collect();
    // The 16-bit pipeline of 1.3.1 kept 8,193 of these levels.
    assert_eq!(distinct.len(), 16_384, "float levels");
    // The stored 16-bit result stays within one level of the input.
    let out = quantize16(&precise);
    for (a, b) in out.pixels().zip(input.pixels()) {
        assert!(a.0[0].abs_diff(b.0[0]) <= 1, "{} vs {}", a.0[0], b.0[0]);
    }
    Ok(())
}

#[test]
fn compatible_with_sixteen_bit_results() -> Result<()> {
    // A typical edit: S curve, channel curve, glow and a radial mask. The
    // float result may differ from 16-bit rounding by at most a few levels.
    let settings = json!({
        "curve":[[0,0],[0.25,0.2],[0.75,0.82],[1,1]],
        "blueCurve":[[0,0.02],[1,0.97]],
        "glow":30,"radius":20,
        "masks":[{"kind":"radial","x":0.5,"y":0.5,"r":0.4,"exposure":0.5,"contrast":20}]
    });
    let img = Rgb16Image::from_fn(96, 64, |x, y| {
        Rgb([(x * 600) as u16, (y * 900) as u16, ((x + y) * 300) as u16])
    });
    let a = apply(img.clone(), &settings, -1)?;
    let b = quantize16(&apply_precise(img, &settings, -1)?);
    assert_eq!(a, b, "apply() is the precise path rounded once");
    let preview = dither8(&apply_precise(ramp(), &settings, -1)?);
    assert_eq!(preview.dimensions(), (128, 128));
    Ok(())
}

#[test]
fn float_tiff_round_trip_is_exact() -> Result<()> {
    let settings = json!({"curve":[[0, 0], [1, 0.125]]});
    let precise = apply_precise(ramp(), &settings, -1)?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("float.tif");
    image::DynamicImage::ImageRgb32F(precise.clone())
        .save_with_format(&path, image::ImageFormat::Tiff)?;
    let back = image::open(&path)?;
    assert_eq!(back.color(), image::ColorType::Rgb32F);
    assert_eq!(back.as_rgb32f().unwrap(), &precise);
    Ok(())
}
