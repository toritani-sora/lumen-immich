//! Noise reduction of RAW photos before demosaicing, by the network that
//! `training/raw-denoise` trains. LightCraft runs it on the sensor's values, on
//! the graphics chip or the processor, once per photo. It keeps the picture that
//! comes out and develops the photo from it, as a RAW with all its headroom.

use crate::native::{Opened, execute, guarded, open_with, session, stamp};
use anyhow::{Context, Result, anyhow, bail};
use lightcraft_engine::{Session, catalog::PhotoId, denoise::PhotoState};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    thread,
    time::{Duration, SystemTime},
};
use tempfile::TempDir;

/// What became of a photo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RawClean {
    /// It can be developed with the setting `rawDenoise` (0 to 100).
    Ready,
    /// The network can't read this photo's sensor, or it is no RAW.
    Unsupported,
    Stopped,
}

/// The network's .onnx, with its `denoise-model.json` beside it, and the folder
/// for its installed copy and the clean pictures.
struct Place {
    model: PathBuf,
    work: PathBuf,
}
static PLACE: Mutex<Option<Place>> = Mutex::new(None);
type Known = HashMap<PathBuf, ((SystemTime, u64), RawClean)>;
static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
/// One photo at a time: the network fills the graphics chip.
static BUSY: Mutex<()> = Mutex::new(());
/// The clean pictures kept, about 100 MB each.
const KEEP: u64 = if cfg!(target_os = "android") { 1 << 30 } else { 8 << 30 };
/// The folder that LightCraft looks for them in, inside of a library.
const SHELF: &str = "denoise";
const MEMORY: &str = "photos.json";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Use the network at `model` and keep what it makes in `work`.
pub fn raw_cleaner(model: &Path, work: &Path) {
    *lock(&PLACE) = Some(Place { model: model.into(), work: work.into() });
    // Libraries of a run that ended early.
    let _ = fs::remove_dir_all(work.join("open"));
    *lock(&KNOWN) = remembered(model, work);
}

/// What `remember` wrote down in an earlier run, unless the network has changed.
fn remembered(model: &Path, work: &Path) -> Option<Known> {
    let v: Value = serde_json::from_slice(&fs::read(work.join(MEMORY)).ok()?).ok()?;
    if v["model"] != manifest(model).ok()?["sha256"] {
        return None;
    }
    let photo = |(path, v): (&String, &Value)| {
        let time = SystemTime::UNIX_EPOCH + Duration::from_nanos(v[0].as_u64()?);
        let state = if v[2] == true { RawClean::Ready } else { RawClean::Unsupported };
        Some((PathBuf::from(path), ((time, v[1].as_u64()?), state)))
    };
    let known: Known = v["photos"].as_object()?.iter().map(photo).collect::<Option<_>>()?;
    // Someone may have deleted pictures.
    let clean = known.values().filter(|(_, state)| *state == RawClean::Ready).count();
    (pictures(&work.join(SHELF)).len() >= clean).then_some(known)
}

/// Write down which photos are clean, so that the next run of the program need
/// not open each of them to find out.
fn remember() -> Result<()> {
    let (model, work) = {
        let place = lock(&PLACE);
        let p = place.as_ref().context("AI モデルが見つかりません。")?;
        (p.model.clone(), p.work.clone())
    };
    let photos: serde_json::Map<String, Value> = lock(&KNOWN)
        .iter()
        .flatten()
        .filter_map(|(path, ((time, size), state))| {
            let time = time.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_nanos() as u64;
            Some((path.to_str()?.to_owned(), json!([time, size, *state == RawClean::Ready])))
        })
        .collect();
    let text = json!({"model": manifest(&model)?["sha256"], "photos": photos}).to_string();
    let new = work.join(MEMORY).with_extension("tmp");
    fs::write(&new, text)?;
    fs::rename(new, work.join(MEMORY))?;
    Ok(())
}

fn work() -> Result<PathBuf> {
    Ok(lock(&PLACE).as_ref().context("AI モデルが見つかりません。")?.work.clone())
}

fn known(path: &Path) -> Option<RawClean> {
    let now = stamp(path).ok()?;
    lock(&KNOWN).as_ref()?.get(path).filter(|(then, _)| *then == now).map(|(_, state)| *state)
}

/// Whether `path` was cleaned before.
pub fn raw_is_clean(path: &Path) -> bool {
    std::path::absolute(path).is_ok_and(|p| known(&p) == Some(RawClean::Ready))
}

/// LightCraft keeps clean pictures only beside a library on disk. Give `s` an
/// empty one of its own that shows all the pictures there are. It has to live as
/// long as the session.
pub(crate) fn attach(s: &mut Session) -> Result<TempDir> {
    let work = work()?;
    let (shelf, open) = (work.join(SHELF), work.join("open"));
    fs::create_dir_all(&shelf)?;
    fs::create_dir_all(&open)?;
    let library = tempfile::tempdir_in(open)?;
    let own = library.path().join(SHELF);
    #[cfg(unix)]
    std::os::unix::fs::symlink(std::path::absolute(&shelf)?, &own)?;
    #[cfg(not(unix))]
    {
        fs::create_dir(&own)?;
        for (file, ..) in pictures(&shelf) {
            if let Some(name) = file.file_name() {
                let _ = fs::hard_link(&file, own.join(name));
            }
        }
    }
    s.set_denoise_models_dir(Some(work.join("models")));
    s.open_library(library.path(), false).map_err(|e| anyhow!("{e}"))?;
    Ok(library)
}

/// Have the noise of the RAW at `path` removed, unless that was done before.
/// `report` gets 0 to 1 and answers whether to go on.
pub fn clean_raw(path: &Path, report: &dyn Fn(f32) -> bool) -> Result<RawClean> {
    let path = std::path::absolute(path)?;
    let _one = lock(&BUSY);
    if let Some(state) = known(&path) {
        return Ok(state);
    }
    let now = stamp(&path)?;
    let state = guarded(|| {
        let mut o = Opened::new(session(), true)?;
        install(&mut o.session)?;
        let id = open_with(&mut o.session, &path)?;
        execute(&mut o.session, "develop.merge", json!({"settings": {"enhance": {"denoise": 100}}}))?;
        let state = make(&mut o.session, id, report)?;
        #[cfg(not(unix))]
        if let Some(library) = &o.library {
            let shelf = work()?.join(SHELF);
            for (file, ..) in pictures(&library.path().join(SHELF)) {
                let to = shelf.join(file.file_name().unwrap_or_default());
                if !to.exists() && fs::hard_link(&file, &to).is_err() {
                    fs::copy(&file, &to)?;
                }
            }
        }
        Ok(state)
    })?;
    if state != RawClean::Stopped {
        trim(KEEP)?;
        lock(&KNOWN).get_or_insert_default().insert(path, (now, state));
        remember()?;
    }
    Ok(state)
}

/// Clean pictures in `folder`: path, size and age.
fn pictures(folder: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    files
        .filter_map(|f| {
            let m = f.metadata().ok().filter(|m| m.is_file())?;
            Some((f.path(), m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH)))
        })
        .collect()
}

/// Delete the oldest clean pictures until `most` bytes are left.
fn trim(most: u64) -> Result<u64> {
    let mut all = pictures(&work()?.join(SHELF));
    all.sort_by_key(|f| f.2);
    let mut total: u64 = all.iter().map(|f| f.1).sum();
    // The one just made stays, however large.
    let spare = all.len().saturating_sub((most > 0) as usize);
    let mut gone = false;
    for (file, size, _) in &all[..spare] {
        if total <= most {
            break;
        }
        if fs::remove_file(file).is_ok() {
            total -= size;
            gone = true;
        }
    }
    if gone {
        // Which photos they belonged to is not written on them.
        *lock(&KNOWN) = None;
        remember()?;
    }
    Ok(total)
}

/// The size of all clean pictures in bytes, after deleting them if `clear`.
pub fn raw_clean_size(clear: bool) -> u64 {
    trim(if clear { 0 } else { u64::MAX }).unwrap_or(0)
}

/// The description that has to lie beside a network.
fn manifest(model: &Path) -> Result<Value> {
    let text = fs::read(model.with_file_name("denoise-model.json")).context("AI モデルが見つかりません。")?;
    Ok(serde_json::from_slice(&text)?)
}

/// Put the network that ships with Lumen in use, instead of an older one.
fn install(s: &mut Session) -> Result<()> {
    let model = lock(&PLACE).as_ref().context("AI モデルが見つかりません。")?.model.clone();
    let manifest = manifest(&model)?;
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

fn make(s: &mut Session, id: PhotoId, report: &dyn Fn(f32) -> bool) -> Result<RawClean> {
    loop {
        execute(s, "denoise.pump", json!({"pace": "full"}))?;
        let done = match s.denoise_photo_state(id) {
            PhotoState::Ready => return Ok(RawClean::Ready),
            PhotoState::NotApplicable | PhotoState::Failed { unsupported: true, .. } => return Ok(RawClean::Unsupported),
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
            return Ok(RawClean::Stopped);
        }
        thread::sleep(Duration::from_millis(40));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_clean_photos_between_runs() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (model, work, photo) =
            (dir.path().join("net.onnx"), dir.path().join("work"), std::path::absolute(dir.path().join("a.arw"))?);
        let describe = |sha: &str| fs::write(dir.path().join("denoise-model.json"), json!({"sha256": sha}).to_string());
        describe("1")?;
        fs::create_dir_all(work.join(SHELF))?;
        fs::write(work.join(SHELF).join("x.lcdn"), b"picture")?;
        fs::write(&photo, b"raw")?;
        raw_cleaner(&model, &work);
        assert!(!raw_is_clean(&photo));
        lock(&KNOWN).get_or_insert_default().insert(photo.clone(), (stamp(&photo)?, RawClean::Ready));
        remember()?;
        raw_cleaner(&model, &work);
        assert!(raw_is_clean(&photo));
        // Another file under the same name.
        fs::write(&photo, b"other raw")?;
        assert!(!raw_is_clean(&photo));
        fs::write(&photo, b"raw")?;
        // A new network has to look at the photos again.
        describe("2")?;
        raw_cleaner(&model, &work);
        assert_eq!(known(&photo), None);
        describe("1")?;
        assert_eq!(raw_clean_size(true), 0);
        raw_cleaner(&model, &work);
        assert_eq!(known(&photo), None);
        Ok(())
    }
}
