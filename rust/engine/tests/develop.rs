use anyhow::Result;
use image::Rgb;
use lumen_engine::{Rgb16Image, auto, develop, merge, metadata, render, setup};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

fn root() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    setup(&root);
    root
}
fn sample() -> PathBuf {
    root().join("samples/20_LightCraft.dng")
}
fn avg(img: &Rgb16Image) -> f64 {
    img.iter().map(|&v| v as f64).sum::<f64>() / img.len() as f64
}

#[test]
fn raw_sensor_native_path() -> Result<()> {
    let source = sample();
    let original = fs::read(&source)?;
    let info = metadata(&source)?;
    assert_eq!(info["raw"], true);
    assert_eq!(info["previewOnly"], false);
    let a = render(&source, &json!({}), 0)?;
    assert_eq!(a.width(), info["width"].as_u64().unwrap() as u32);
    assert_eq!(a.height(), info["height"].as_u64().unwrap() as u32);
    assert!(a.iter().any(|&value| value % 257 != 0));
    let b = render(
        &source,
        &json!({"exposure":-1,"temp":15,"lensProfile":true}),
        400,
    )?;
    assert_eq!(b.width().max(b.height()), 400);
    assert!(avg(&a) > avg(&b));
    assert!(auto(&source)?.as_object().is_some_and(|o| o.len() == 8));
    assert_eq!(original, fs::read(source)?);
    Ok(())
}

#[test]
fn develop_from_rgb16_continues_full_precision() -> Result<()> {
    root();
    let image = Rgb16Image::from_pixel(233, 109, Rgb([27104, 11213, 23145]));
    let before = image.clone();
    assert_eq!(develop(&image, &json!({}))?, image);
    let processed = develop(
        &image,
        &json!({
            "profile":"film.warm-print","profileAmount":85,
            "exposure":1.4,"gradeHue1":220,"gradeSat1":20,
            "tint":-10,"sat5":15, "noise":10, "clarity":12
        }),
    )?;
    assert!(avg(&processed) > avg(&image));
    assert_eq!(processed.dimensions(), image.dimensions());
    assert_eq!(image, before);
    Ok(())
}

#[test]
fn merge_isolated_originals() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (mode, settings) in [
        ("hdr", json!({"deghost":"low"})),
        ("panorama", json!({"projection":"spherical"})),
    ] {
        let src = dir.path().join(format!("{mode} 写真"));
        let status = Command::new(lumen_engine::lightcraft_path(&root()))
            .args(["synth-merge", mode, "-o"])
            .arg(&src)
            .output()?
            .status;
        assert!(status.success());
        let mut inputs = fs::read_dir(&src)?
            .map(|entry| entry.map(|e| e.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        inputs.sort();
        let dest = dir.path().join(format!("{mode} 合成.dng"));
        let mut options: Value = settings;
        options["mode"] = json!(mode);
        merge(&inputs, &dest, &options)?;
        assert_eq!(metadata(&dest)?["raw"], true);
        assert!(merge(&inputs, &dest, &options).is_err());
        assert_eq!(fs::read_dir(src)?.count(), inputs.len());
    }
    Ok(())
}
