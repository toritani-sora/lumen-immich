//! Check the native decoder on a camera file without writing any output.
use anyhow::{Context, Result};
use lumen_engine::{metadata, render, setup};
use serde_json::json;
use std::{env, path::Path};

fn main() -> Result<()> {
    let arg = env::args_os()
        .nth(1)
        .context("RAW ファイルを指定してください。")?;
    let source = Path::new(&arg);
    setup(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    let info = metadata(source)?;
    let corrected = render(source, &json!({"lensProfile":true, "shadows":20}), 1024)?;
    let full = render(source, &json!({}), 0)?;
    println!(
        "RAW {} | {} × {} | preview {} × {} | lens profile {}",
        info["raw"],
        full.width(),
        full.height(),
        corrected.width(),
        corrected.height(),
        info["hasLensProfile"]
    );
    Ok(())
}
