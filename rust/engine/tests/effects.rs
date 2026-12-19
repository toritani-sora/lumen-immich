use anyhow::Result;
use image::Rgb;
use lumen_engine::{Rgb16Image, apply, render, setup};
use serde_json::json;
use std::path::Path;

fn patch() -> Rgb16Image {
    Rgb16Image::from_pixel(121, 81, Rgb([20_000, 25_000, 30_000]))
}

#[test]
fn tone_curve_has_smooth_turns_without_overshoot() -> Result<()> {
    let ramp = Rgb16Image::from_fn(256, 256, |x, y| Rgb([(x + 256 * y) as u16; 3]));
    let identity = apply(ramp.clone(), &json!({"curve":[[0,0],[1,1]]}), -1)?;
    assert_eq!(identity, ramp);
    let settings = json!({
        "redCurve":[[0,0],[0.5,1],[1,0]],
        "greenCurve":[[0,0.1],[0.03,0.38],[0.48,0.38],[0.51,0.44],[1,0.9]],
        "blueCurve":[[1,0],[0,1]]
    });
    let out = apply(ramp, &settings, -1)?;
    let mut last = 0u16;
    for (i, pixel) in out.pixels().enumerate() {
        let x = i as f64 / 65535.0;
        // A peak at the midpoint yields a parabola, not two straight lines.
        let arc = (4.0 * x * (1.0 - x) * 65535.0).round() as u16;
        assert!(pixel[0].abs_diff(arc) <= 1);
        assert!(pixel[1] >= last);
        if (0.03..=0.48).contains(&x) {
            assert_eq!(pixel[1], 24903);
        }
        last = pixel[1];
        assert_eq!(pixel[2], 65535 - i as u16);
    }
    Ok(())
}

#[test]
fn master_curve_precedes_channels_and_partial_domains_extend_flat() -> Result<()> {
    let source = Rgb16Image::from_pixel(1, 1, Rgb([16384; 3]));
    let result = apply(
        source,
        &json!({
            "curve":[[0,0],[0.5,1],[1,0]],
            "redCurve":[[0,1],[1,0]],
            "greenCurve":[[0.25,0.1],[0.5,0.3],[0.5,0.7]],
            "blueCurve":[[0.2,0.2]]
        }),
        -1,
    )?;
    let pixel = result.get_pixel(0, 0);
    assert!(pixel[0].abs_diff(16383) <= 1);
    assert_eq!(pixel[1], 45875);
    assert_eq!(pixel[2], 13107);
    Ok(())
}

#[test]
fn geometry_and_rgb_curves() -> Result<()> {
    let source = patch();
    let settings = json!({
        "turn":1, "flipY":true, "angle":13.5, "crop":[0.1,0.2,0.9,0.8],
        "curve":[[0.,0.],[1.,0.5]],"redCurve":[[0.,1.],[1.,0.]]
    });
    let result = apply(source.clone(), &settings, -1)?;
    assert_eq!(result.dimensions(), (65, 73));
    for p in result.pixels() {
        assert!(p[0].abs_diff(55_535) <= 1);
        assert!(p[1].abs_diff(12_500) <= 1);
        assert!(p[2].abs_diff(15_000) <= 1);
    }
    assert!(apply(source, &json!({"crop":[0.6,0.5,0.1,0.8]}), -1).is_err());
    Ok(())
}

#[test]
fn brush_eraser_healing_and_overlay() -> Result<()> {
    let original = patch();
    let strokes = json!([
        {"p":[[0.2,0.5],[0.8,0.5]],"size":0.22},
        {"p":[[0.5,0.5]],"size":0.10,"erase":true}
    ]);
    let settings = json!({"masks":[{"kind":"brush","strokes":strokes,"feather":1,"exposure":1.5}]});
    let adjusted = apply(original.clone(), &settings, -1)?;
    assert_eq!(adjusted.get_pixel(60, 40), original.get_pixel(60, 40));
    assert!(adjusted.get_pixel(80, 40)[0] > original.get_pixel(80, 40)[0]);
    let overlay = apply(original.clone(), &settings, 0)?;
    assert!(overlay.get_pixel(80, 40)[1] < original.get_pixel(80, 40)[1]);
    let mut marked = original.clone();
    marked.put_pixel(80, 40, Rgb([65535, 0, 0]));
    let repaired = apply(marked, &json!({"heal":strokes}), -1)?;
    assert_eq!(repaired, original);
    Ok(())
}

#[test]
fn local_adjustments_preserve_unmasked_areas() -> Result<()> {
    let original = patch();
    let settings = json!({"masks":[
        {"kind":"radial","r":0.22,"exposure":1.,"temp":12},
        {"kind":"linear","r":0.25,"exposure":-2,"invert":true},
        {"kind":"luma","center":60,"r":0.3,"hidden":true,"contrast":20}
    ]});
    let result = apply(original.clone(), &settings, -1)?;
    assert_eq!(result.get_pixel(0, 0), original.get_pixel(0, 0));
    assert!(result.get_pixel(0, 80)[0] < original.get_pixel(0, 80)[0]);
    assert!(result.get_pixel(60, 40)[0] > original.get_pixel(60, 40)[0]);
    let mut points = original.clone();
    points.put_pixel(60, 40, Rgb([65535; 3]));
    let glowed = apply(
        points,
        &json!({"glow":100,"radius":100,"glowStyle":"halation"}),
        -1,
    )?;
    assert!(glowed.get_pixel(59, 40)[0] > original.get_pixel(59, 40)[0]);
    assert_eq!(glowed.get_pixel(0, 0), original.get_pixel(0, 0));
    Ok(())
}

#[test]
fn scene_mask_and_depth_use_packaged_models() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    setup(&root);
    lumen_ai::setup(&root);
    let path = root.join("samples/01_1470770841072-f978cf4d019e.jpg");
    let frame = render(&path, &json!({}), 600)?;
    let mut settings = json!({"masks":[{"kind":"sky","exposure":-1.5}]});
    let modified = apply(frame.clone(), &settings, -1)?;
    let change = |row: u32| -> u64 {
        (0..frame.width())
            .map(|x| u64::from(frame.get_pixel(x, row)[1].abs_diff(modified.get_pixel(x, row)[1])))
            .sum()
    };
    assert!(change(10) > change(frame.height() - 10));
    settings["blur"] = json!(90);
    settings["focus"] = json!(55);
    let blurred = apply(frame, &settings, -1)?;
    assert_ne!(modified.as_raw(), blurred.as_raw());
    Ok(())
}

#[test]
fn geometry_only_frames_match_the_float_route() -> Result<()> {
    use lumen_engine::{apply_geometry8, apply_precise, dither8, only_geometry};
    let rgb8 = image::RgbImage::from_fn(97, 61, |x, y| {
        image::Rgb([(x * 7 % 256) as u8, (y * 11 % 256) as u8, ((x + y) * 5 % 256) as u8])
    });
    let wide = Rgb16Image::from_raw(97, 61, rgb8.as_raw().iter().map(|&v| u16::from(v) * 257).collect())
        .unwrap();
    for s in [
        json!({}),
        json!({"turn":1,"flipX":true,"crop":[0.1,0.2,0.9,0.7]}),
        json!({"turn":-1,"flipY":true,"exposure":30,"masks":[{"exposure":0}]}),
    ] {
        assert!(only_geometry(&s, -1), "{s}");
        let fast = apply_geometry8(rgb8.clone(), &s)?;
        let slow = dither8(&apply_precise(wide.clone(), &s, -1)?);
        assert_eq!(fast.dimensions(), slow.dimensions(), "{s}");
        assert_eq!(fast.as_raw(), slow.as_raw(), "{s}");
    }
    for s in [
        json!({"angle":2}),
        json!({"curve":[[0,0],[1,0.9]]}),
        json!({"glow":20}),
        json!({"masks":[{"exposure":10}]}),
        json!({"heal":[{"points":[[0.5,0.5]]}]}),
    ] {
        assert!(!only_geometry(&s, -1), "{s}");
    }
    assert!(!only_geometry(&json!({}), 0));
    Ok(())
}

#[test]
fn straight_curves_change_nothing() {
    use lumen_engine::{active_curve, only_geometry};
    assert!(active_curve(&json!([[0.0, 0.0], [1.0, 1.0]])).is_none());
    assert!(active_curve(&json!([[0, 0], [1, 1]])).is_none());
    assert!(active_curve(&json!([])).is_none());
    assert!(active_curve(&json!([[0.0, 0.0], [1.0, 0.9]])).is_some());
    assert!(only_geometry(&json!({"curve":[[0.0,0.0],[1.0,1.0]]}), -1));
}
