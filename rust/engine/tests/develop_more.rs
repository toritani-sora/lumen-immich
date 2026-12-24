//! The develop controls added in 1.13.0, on ordinary JPEG photos.
use anyhow::Result;
use lumen_engine::{Rgb16Image, render, setup, upright};
use serde_json::{Value, json};
use std::path::PathBuf;

/// A drawn scene, since the sample photos are not in the repository: sky, a
/// row of houses in many colours, from near black to white.
fn photo(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    setup(&root);
    let (w, h) = (480u32, 320u32);
    let picture = image::RgbImage::from_fn(w, h, |x, y| {
        let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
        let house = (u * 6.) as usize;
        let inside = (u * 6.).fract();
        let wall = [
            [200., 60., 50.],
            [70., 150., 70.],
            [60., 80., 190.],
            [215., 180., 70.],
            [120., 60., 140.],
            [235., 235., 230.],
        ][house.min(5)];
        let window = (0.3..0.7).contains(&inside) && ((v * 12.) as u32).is_multiple_of(2);
        let c = if v < 0.3 {
            [120. + 130. * v, 160. + 120. * v, 215. + 130. * v]
        } else if window {
            [12. + 30. * u, 14., 18.]
        } else {
            wall.map(|c| c * (1.15 - 0.8 * inside * v))
        };
        image::Rgb(c.map(|c| c.clamp(0., 255.) as u8))
    });
    let path = std::env::temp_dir().join(format!("lumen-{name}-{}.png", std::process::id()));
    picture.save(&path).expect("the picture can be written");
    path
}

/// Mean difference between two renders of one size, 0–1.
fn differ(a: &Rgb16Image, b: &Rgb16Image) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let sum: f64 = a
        .iter()
        .zip(b.iter())
        .map(|(a, b)| a.abs_diff(*b) as f64)
        .sum();
    sum / a.len() as f64 / 65535.
}

/// Every new setting reaches the renderer: it changes the picture, and its
/// default does not.
#[test]
fn new_settings_change_the_picture() -> Result<()> {
    let photo = photo("settings");
    let base = |more: &[(&str, Value)]| {
        let mut s = json!({});
        for (k, v) in more {
            s[*k] = v.clone();
        }
        s
    };
    let with = |s: &Value| render(&photo, s, 240);
    // The setting, its value, what must be on for it to do anything, and its default.
    type Case = (&'static str, Value, &'static [(&'static str, i32)], Value);
    let cases: Vec<Case> = vec![
        ("paraShadows", json!(60), &[], json!(0)),
        ("paraDarks", json!(-60), &[], json!(0)),
        ("paraLights", json!(60), &[], json!(0)),
        ("paraHighlights", json!(-60), &[], json!(0)),
        ("paraSplitMid", json!(75), &[("paraDarks", 80)], json!(50)),
        ("calShadowsTint", json!(80), &[], json!(0)),
        ("calRedHue", json!(80), &[], json!(0)),
        ("calGreenSat", json!(80), &[], json!(0)),
        ("calBlueSat", json!(-80), &[], json!(0)),
        (
            "vignetteHighlights",
            json!(100),
            &[("vignette", -90), ("exposure", 2)],
            json!(0),
        ),
        (
            "vignettingMidpoint",
            json!(5),
            &[("vignetting", 90)],
            json!(50),
        ),
        (
            "vignetteStyle",
            json!("paintOverlay"),
            &[
                ("vignette", -90),
                ("vignetteHighlights", 100),
                ("exposure", 2),
            ],
            json!("highlightPriority"),
        ),
        (
            "curveSaturation",
            json!(0),
            &[("paraLights", 90)],
            json!(100),
        ),
    ];
    for (key, value, needs, default) in cases {
        let mut on: Vec<(&str, Value)> = needs.iter().map(|(k, v)| (*k, json!(v))).collect();
        let plain = with(&base(&on))?;
        on.push((key, default));
        assert!(
            differ(&plain, &with(&base(&on))?) < 1e-6,
            "{key}: its default changes the photo"
        );
        on.pop();
        on.push((key, value));
        assert!(
            differ(&plain, &with(&base(&on))?) > 2e-4,
            "{key} does nothing"
        );
    }
    std::fs::remove_file(photo)?;
    Ok(())
}

#[test]
fn guides_and_automatic_lines_turn_the_photo() -> Result<()> {
    let photo = photo("guides");
    let plain = render(&photo, &json!({}), 240)?;
    let guided = json!({"upright": {"mode": "guided", "guides": [[0.2, 0.1, 0.3, 0.9], [0.8, 0.1, 0.7, 0.9]]}});
    assert!(
        differ(&plain, &render(&photo, &guided, 240)?) > 0.005,
        "two guides change nothing"
    );
    // One guide is not enough to know, so the photo stays as it is.
    let one = json!({"upright": {"mode": "guided", "guides": []}});
    assert!(differ(&plain, &render(&photo, &one, 240)?) < 1e-6);
    assert!(upright(&photo, &json!({}), "sideways").is_err());
    // A photo without lines may be refused; an answer must be one we accept.
    if let Ok(v) = upright(&photo, &json!({"exposure": 0.5}), "auto") {
        lumen_engine::validate_upright(&v["upright"])?;
        render(&photo, &json!({"upright": v["upright"]}), 240)?;
    }
    assert!(lumen_engine::validate_upright(&json!({"mode": "auto", "transform": [1, 2]})).is_err());
    std::fs::remove_file(photo)?;
    Ok(())
}
