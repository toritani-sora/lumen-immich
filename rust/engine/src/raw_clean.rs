//! Noise reduction of RAW photos before demosaicing, by the network that
//! `training/raw-denoise` trains. LightCraft runs it on the sensor's values, on
//! the graphics chip or the processor, and develops the picture it makes.

use crate::{
    Rgb16Image,
    native::{UNREADABLE, execute, exported, guarded, open_with, session},
};
use anyhow::{Context, Result, anyhow, bail};
use lightcraft_engine::{Session, catalog::PhotoId, denoise::PhotoState};
use serde_json::{Value, json};
use std::{fs, path::Path, sync::Mutex, thread, time::Duration};

/// What became of a photo.
pub enum RawClean {
    Done(Rgb16Image),
    /// The network can't read this photo's sensor, or it is no RAW.
    Unsupported,
    Stopped,
}

/// One photo at a time: the network fills the graphics chip.
static BUSY: Mutex<()> = Mutex::new(());

/// The photo at `path` in full size, developed with `edits` (LightCraft
/// settings) from sensor values without noise. `model` is the network's .onnx
/// with its `denoise-model.json` beside it. `work` keeps the installed copy and
/// what LightCraft learned about the graphics chip. `report` gets 0 to 1 and
/// answers whether to go on.
pub fn clean_raw(
    path: &Path,
    edits: &Value,
    model: &Path,
    work: &Path,
    report: &dyn Fn(f32) -> bool,
) -> Result<RawClean> {
    let _one = BUSY.lock().unwrap_or_else(|p| p.into_inner());
    fs::create_dir_all(work)?;
    // The denoised sensor values are only needed until the photo is developed.
    let library = tempfile::tempdir_in(work)?;
    guarded(|| {
        let mut s = session();
        s.set_denoise_models_dir(Some(work.join("models")));
        s.open_library(library.path(), false).map_err(|e| anyhow!("{e}"))?;
        install(&mut s, model)?;
        let id = open_with(&mut s, path)?;
        let mut settings = edits.as_object().cloned().unwrap_or_default();
        settings.insert("enhance".into(), json!({"denoise": 100}));
        execute(&mut s, "develop.merge", json!({"settings": settings}))?;
        match make(&mut s, id, report)? {
            Some(true) => Ok(RawClean::Done(exported(&mut s, id, 0)?)),
            Some(false) => Ok(RawClean::Unsupported),
            None => Ok(RawClean::Stopped),
        }
    })
}

/// Put the network that ships with Lumen in use, instead of an older one.
fn install(s: &mut Session, model: &Path) -> Result<()> {
    let manifest = fs::read(model.with_file_name("denoise-model.json")).context("AI モデルが見つかりません。")?;
    let manifest: Value = serde_json::from_slice(&manifest)?;
    let id = manifest["id"].as_str().context("AI モデルの説明を読み取れません。")?;
    let run = |s: &mut Session, command: &str, params: Value| s.execute(command, &params).map_err(|e| anyhow!("{e}"));
    let list = run(s, "denoise.models.list", json!({}))?;
    let have = list["models"].as_array().into_iter().flatten().find(|m| m["id"] == id && m["installed"] == true);
    if let Some(have) = have {
        if have["sha256"] == manifest["sha256"] {
            if have["selected"] != true {
                run(s, "denoise.models.select", json!({"id": id}))?;
            }
            return Ok(());
        }
        run(s, "denoise.models.remove", json!({"id": id}))?;
    }
    run(s, "denoise.models.install", json!({"path": model, "acknowledged": true}))?;
    Ok(())
}

/// Have the sensor values of `id` cleaned: whether they could be, or `None` if
/// `report` stopped it.
fn make(s: &mut Session, id: PhotoId, report: &dyn Fn(f32) -> bool) -> Result<Option<bool>> {
    loop {
        execute(s, "denoise.pump", json!({"pace": "full"}))?;
        let done = match s.denoise_photo_state(id) {
            PhotoState::Ready => return Ok(Some(true)),
            PhotoState::NotApplicable | PhotoState::Failed { unsupported: true, .. } => return Ok(Some(false)),
            PhotoState::Failed { why, .. } => bail!("ノイズ除去に失敗しました。{why}"),
            PhotoState::Running { done, total } => done as f32 / total.max(1) as f32,
            PhotoState::Queued { .. } | PhotoState::Idle => 0.,
        };
        if !report(done) {
            execute(s, "denoise.cancel", json!({"all": true}))?;
            // Let the last tiles end before their folder goes away.
            while execute(s, "denoise.pump", json!({"pace": "pause"}))?["running"] != json!(null) {
                thread::sleep(Duration::from_millis(20));
            }
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(40));
    }
}
