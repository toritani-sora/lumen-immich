//! Read-only Immich snapshots. Existing content and historical manifests are never overwritten.
mod daily;
mod supplement;
mod viewer;
use super::*;
use anyhow::{ensure, Context};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::json;
use sha1::Sha1;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed},
};
pub use supplement::export_database;
use tempfile::NamedTempFile;

fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str().context("Missing asset data")
}
fn directory(parent: &Path, name: &str) -> Result<PathBuf> {
    let p = parent.join(name);
    if !p.try_exists()? {
        if let Err(e) = fs::create_dir(&p) {
            if e.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(e.into());
            }
        }
    }
    ensure!(
        fs::symlink_metadata(&p)?.is_dir() && daily::regular(&fs::symlink_metadata(&p)?),
        "Invalid backup directory"
    );
    Ok(p)
}
fn save_new(file: &Path, contents: &[u8]) -> Result<()> {
    let mut tmp = NamedTempFile::new_in(file.parent().context("no parent")?)?;
    tmp.write_all(contents)?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(file)?;
    Ok(())
}
fn original_name(v: &Value) -> Result<String> {
    let hash = STANDARD.decode(field(v, "checksum")?)?;
    ensure!(hash.len() == 20);
    let ext = field(v, "originalFileName")?
        .rsplit_once('.')
        .map(|x| x.1)
        .filter(|s| !s.is_empty() && s.len() <= 12 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
        .unwrap_or("bin")
        .to_ascii_lowercase();
    let hex = hash.iter().map(|b| format!("{b:02x}")).collect::<String>();
    Ok(format!("{hex}.{ext}"))
}
fn verify_saved(file: &Path, checksum: &str) -> Result<u64> {
    ensure!(
        fs::symlink_metadata(file)?.is_file() && daily::regular(&fs::symlink_metadata(file)?),
        "Invalid original"
    );
    let mut file = fs::File::open(file)?;
    let mut hash = Sha1::new();
    let n = std::io::copy(&mut file, &mut hash)?;
    ensure!(
        n > 0 && STANDARD.encode(hash.finalize()) == checksum,
        "Local checksum mismatch"
    );
    Ok(n)
}
impl ImmichClient {
    fn backup_inventory(&self) -> Result<Vec<Value>> {
        let me = self.json(self.request(Method::GET, "users/me")?, "user.read")?;
        let uid = response_id(&me)?;
        let totals = self.json(
            self.request(Method::GET, "assets/statistics")?,
            "asset.read",
        )?;
        let mut entries = BTreeMap::new();
        for typ in ["IMAGE", "VIDEO"] {
            let mut params = json!({"filter":{"type":{"eq":typ},"trashedAt":{"eq":null}},"size":500,"withExif":true,"withPeople":false,"withStacked":true});
            let mut seen = BTreeSet::new();
            loop {
                let resp = self.json(
                    self.request(Method::POST, "search/metadata")?.json(&params),
                    "asset.read",
                )?;
                let a = &resp["assets"];
                for v in a["items"].as_array().context("missing items")? {
                    if v["ownerId"] != uid {
                        continue;
                    }
                    ensure!(v["type"] == typ && v["isTrashed"] != true);
                    let id = response_id(v)?;
                    let file = original_name(v)?;
                    let mut item = json!({"bytes":v["exifInfo"]["fileSizeInByte"],"local":format!("originals/{}/{file}",&file[..2])});
                    for key in [
                        "id",
                        "type",
                        "originalFileName",
                        "originalPath",
                        "checksum",
                        "fileCreatedAt",
                        "fileModifiedAt",
                        "livePhotoVideoId",
                        "visibility",
                        "ownerId",
                    ] {
                        item[key] = v[key].clone();
                    }
                    entries.insert(id.to_owned(), item);
                }
                let Some(cursor) = a["nextCursor"].as_str().filter(|s| !s.is_empty()) else {
                    break;
                };
                ensure!(seen.insert(cursor.to_string()), "Repeated cursor");
                params["cursor"] = json!(cursor);
            }
        }
        let entries = entries.into_values().collect::<Vec<_>>();
        let ni = entries.iter().filter(|v| v["type"] == "IMAGE").count();
        let nv = entries.len() - ni;
        let bytes = entries
            .iter()
            .filter_map(|v| v["bytes"].as_u64())
            .collect::<Vec<_>>();
        println!(
            "images {ni}/{} videos {nv}/{} bytes {} max {:?} sizes {} paths {} linked {}",
            totals["images"],
            totals["videos"],
            bytes.iter().sum::<u64>(),
            bytes.iter().max(),
            bytes.len(),
            entries
                .iter()
                .filter(|v| v["originalPath"].is_string())
                .count(),
            entries
                .iter()
                .filter(|v| v["livePhotoVideoId"].is_string())
                .count()
        );
        ensure!(
            !entries.is_empty()
                && ni >= totals["images"].as_u64().context("stats")? as usize
                && nv >= totals["videos"].as_u64().context("stats")? as usize,
            "Incomplete inventory"
        );
        Ok(entries)
    }
    fn backup_one(&self, v: &Value, base: &Path, check: bool, fast: bool) -> Result<(u64, bool)> {
        let name = original_name(v)?;
        let dir = directory(base, &name[..2])?;
        let file = dir.join(name);
        let expected = field(v, "checksum")?;
        if fast && file.try_exists()? {
            let meta = fs::symlink_metadata(&file)?;
            ensure!(daily::regular(&meta) && meta.is_file());
            if meta.len() > 0 && v["bytes"] == meta.len() {
                return Ok((meta.len(), false));
            }
        }
        if file.try_exists()? || check {
            return Ok((verify_saved(&file, expected)?, false));
        }
        let id = response_id(v)?;
        if fast {
            daily::space(&dir, v["bytes"].as_u64().unwrap_or(32 * 1024 * MIB))?;
        }
        let mut tmp = NamedTempFile::new_in(dir)?;
        let mut sha = Sha1::new();
        let req = self
            .request(Method::GET, &format!("assets/{id}/original?edited=false"))?
            .timeout(Duration::from_secs(1800));
        let res = self.send(req, "asset.download")?;
        ensure!(res.status().as_u16() == 200);
        transfer(
            res,
            v["bytes"]
                .as_u64()
                .filter(|s| *s > 0)
                .unwrap_or(32 * 1024 * MIB),
            |data| {
                tmp.write_all(data)?;
                sha.update(data);
                Ok(())
            },
        )?;
        ensure!(
            STANDARD.encode(sha.finalize()) == expected,
            "Remote checksum mismatch"
        );
        if let Some(n) = v["bytes"].as_u64().filter(|n| *n > 0) {
            ensure!(tmp.as_file().metadata()?.len() == n, "Size mismatch");
        }
        tmp.as_file().sync_data()?;
        tmp.persist_noclobber(&file)?;
        Ok((verify_saved(&file, expected)?, true))
    }
    pub fn backup_run(&self, root: &Path, mode: &str) -> Result<()> {
        ensure!(
            matches!(
                mode,
                "list"
                    | "backup"
                    | "check"
                    | "database"
                    | "sidecars"
                    | "status"
                    | "daily"
                    | "incremental"
            ),
            "Unrecognized backup operation"
        );
        ensure!(
            daily::regular(&fs::symlink_metadata(root)?) && root.is_dir(),
            "Invalid root"
        );
        let scheduled = matches!(mode, "daily" | "incremental");
        let name = chrono::Local::now().format("%Y%m%d-%H%M%S-%f").to_string();
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join("backup.lock"))?;
        lock.try_lock().context("Another backup is running")?;
        if scheduled {
            daily::space(root, 0)?;
        }
        let pin = root.join("connection-id.txt");
        if pin.try_exists()? {
            ensure!(
                fs::read_to_string(&pin)? == self.scope,
                "Lumen connection changed"
            );
        } else {
            ensure!(!scheduled && mode != "check" && mode != "status");
            save_new(&pin, self.scope.as_bytes())?;
        }
        ensure!(
            self.version()? == (3, 4),
            "Check Immich compatibility before proceeding"
        );
        if mode == "status" {
            return self.health_check(root, &name);
        }
        let reports = directory(root, "reports")?;
        let mut health = Ok(());
        if scheduled {
            health = self.health_check(root, &name);
        }
        let weekly = mode == "daily" && !daily::recent(&reports, ".checked")?;
        let fast = scheduled && !weekly;
        if mode == "database" {
            return self.backup_database(root);
        }
        let db = if mode == "daily" {
            self.backup_database(root)
        } else {
            Ok(())
        };
        let rows = self.backup_inventory()?;
        if mode == "sidecars" {
            return self.backup_sidecars(
                root,
                &rows,
                &chrono::Local::now().format("%Y%m%d-%H%M%S-%f").to_string(),
            );
        }
        if mode == "list" {
            return Ok(());
        }
        let base = directory(root, "originals")?;
        let catalog = directory(root, "catalog")?;
        let manifest = daily::manifest(&catalog, &rows)?;

        if scheduled {
            let mut seen = std::collections::HashMap::new();
            let mut estimate = 0u64;
            let mut collisions = Vec::new();
            for v in &rows {
                let path = field(v, "originalPath")?;
                if let Some(first) = seen.insert(path, v) {
                    if first["checksum"] != v["checksum"] {
                        collisions.push(json!({"a":first["id"],"b":v["id"],"path":path}));
                    }
                }
                let file = original_name(v)?;
                if !base.join(&file[..2]).join(&file).try_exists()? {
                    estimate = estimate.saturating_add(v["bytes"].as_u64().unwrap_or(0))
                }
            }
            if !collisions.is_empty() {
                save_new(
                    &reports.join(format!("{name}.conflicts.json")),
                    &serde_json::to_vec_pretty(&collisions)?,
                )?;
                health = Err(anyhow::anyhow!("Multiple checksums for one server path"));
            }
            daily::space(root, estimate)?;
        }
        let next = AtomicUsize::new(0);
        let done = AtomicUsize::new(0);
        let downloaded = AtomicUsize::new(0);
        let total = AtomicU64::new(0);
        let failed = Mutex::new(vec![]);
        let start = std::time::Instant::now();
        let worker = || {
            while let Some(v) = rows.get(next.fetch_add(1, Relaxed)) {
                let mut r = self.backup_one(v, &base, mode == "check", fast);
                if mode != "check" && r.is_err() {
                    std::thread::sleep(Duration::from_millis(1400));
                    r = self.backup_one(v, &base, false, fast);
                }
                match r {
                    Ok((size, new)) => {
                        total.fetch_add(size, Relaxed);
                        if new {
                            downloaded.fetch_add(1, Relaxed);
                        }
                    }
                    Err(_) => {
                        failed.lock().unwrap().push(v["id"].clone());
                    }
                }
                let d = done.fetch_add(1, Relaxed) + 1;
                if d.is_multiple_of(500) || d == rows.len() {
                    println!(
                        "{d}/{} new={} bytes={} failed={} elapsed={}s",
                        rows.len(),
                        downloaded.load(Relaxed),
                        total.load(Relaxed),
                        failed.lock().unwrap().len(),
                        start.elapsed().as_secs()
                    )
                }
            }
        };
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(worker);
            }
        });
        let errors = failed.into_inner().unwrap();
        let summary = json!({"mode":mode,"manifest":manifest,"allHashed":!fast, "count":rows.len(),"new":downloaded.load(Relaxed),"bytes":total.load(Relaxed),"failed":errors});
        save_new(
            &catalog.join(format!("{name}.result.json")),
            &serde_json::to_vec_pretty(&summary)?,
        )?;
        // The other copies and their history remain usable even when one file is unreadable.
        let xmp = if mode == "daily" {
            self.backup_sidecars(root, &rows, &name)
        } else {
            Ok(())
        };
        if scheduled && !errors.is_empty() {
            let rescue = directory(root, "rescue")?;
            let mut rescued = Vec::new();
            for v in &rows {
                if errors.contains(&v["id"]) {
                    let file = original_name(v)?;
                    if base.join(&file[..2]).join(&file).is_file()
                        && self.backup_one(v, &rescue, false, false).is_ok()
                    {
                        rescued.push(
                            json!({"id":v["id"],"local":format!("rescue/{}/{file}",&file[..2])}),
                        );
                    }
                }
            }
            save_new(
                &reports.join(format!("{name}.rescue.json")),
                &serde_json::to_vec_pretty(&rescued)?,
            )?;
        }
        ensure!(errors.is_empty(), "Backup incomplete");
        if mode != "check" {
            viewer::refresh(root, &rows)?;
        }
        xmp?;
        if !fast {
            save_new(
                &reports.join(format!("{name}.checked")),
                manifest.as_bytes(),
            )?;
        }
        db?;
        health?;
        Ok(())
    }
}
