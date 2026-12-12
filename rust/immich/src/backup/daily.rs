use super::*;
/// Leave a reserve on the backup volume. Do not follow junctions on Windows.
pub(super) fn regular(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        (meta.file_attributes() & 0x400) == 0
    }
    #[cfg(not(windows))]
    {
        !meta.is_symlink()
    }
}
pub(super) fn space(path: &Path, needed: u64) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let dir: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0;
        // SAFETY: dir is null-terminated and the result pointer is valid until the call returns.
        ensure!(
            unsafe {
                GetDiskFreeSpaceExW(
                    dir.as_ptr(),
                    &mut free,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            } != 0
        );
        ensure!(
            free > needed.saturating_add(20 * 1024 * MIB),
            "Less than 20 GiB free after backup"
        );
    }
    #[cfg(not(windows))]
    let _ = (path, needed);
    Ok(())
}
pub(super) fn recent(dir: &Path, ending: &str) -> Result<bool> {
    if !dir.try_exists()? {
        return Ok(false);
    }
    for file in fs::read_dir(dir)? {
        let file = file?;
        if file.file_name().to_string_lossy().ends_with(ending)
            && file.file_type()?.is_file()
            && file
                .metadata()?
                .modified()?
                .elapsed()
                .is_ok_and(|age| age < Duration::from_secs(6 * 86400 + 12 * 3600))
        {
            return Ok(true);
        }
    }
    Ok(false)
}
pub(super) fn manifest(dir: &Path, rows: &[Value]) -> Result<String> {
    let data = serde_json::to_vec_pretty(rows)?;
    let id = format!("{:x}.json", Sha256::digest(&data));
    let path = dir.join(&id);
    if path.try_exists()? {
        ensure!(fs::read(&path)? == data, "Catalog changed")
    } else {
        save_new(&path, &data)?
    }
    Ok(id)
}
fn database_current(filename: &str) -> bool {
    filename
        .split('-')
        .filter_map(|t| chrono::NaiveDateTime::parse_from_str(t, "%Y%m%dT%H%M%S").ok())
        .any(|date| {
            let age = chrono::Local::now()
                .naive_local()
                .signed_duration_since(date)
                .num_hours();
            (-14..=48).contains(&age)
        })
}

impl ImmichClient {
    pub(super) fn health_check(&self, root: &Path, stamp: &str) -> Result<()> {
        let dir = directory(root, "reports")?;
        let counts = self.json(
            self.request(Method::GET, "admin/integrity/summary")?,
            "maintenance",
        )?;
        let baseline = root.join("untracked").join("index.json");
        let mut known = BTreeSet::new();
        let mut expected = BTreeMap::new();
        if baseline.try_exists()? {
            let entries: Vec<Value> = serde_json::from_slice(&fs::read(baseline)?)?;
            for entry in entries {
                let path = field(&entry, "remote")?.to_owned();
                known.insert(path.clone());
                expected.insert(path, entry);
            }
        }
        let mut unknown = Vec::new();
        let mut changed = Vec::new();
        let mut paths = BTreeSet::new();
        let mut cursors = BTreeSet::new();
        let mut cursor = None;
        loop {
            let mut req = self.request(
                Method::GET,
                "admin/integrity/report?type=untracked_file&limit=500",
            )?;
            if let Some(c) = cursor.take() {
                req = req.query(&[("cursor", c)]);
            }
            let v = self.json(req, "maintenance")?;
            for row in v["items"].as_array().context("untracked")? {
                let path = field(row, "path")?;
                paths.insert(path.to_owned());
                if let Some(e) = expected.get(path) {
                    let id = response_id(row)?;
                    let mut hash = Sha256::new();
                    let response = self.send(
                        self.request(Method::GET, &format!("admin/integrity/report/{id}/file"))?,
                        "maintenance",
                    );
                    let valid = response
                        .and_then(|r| {
                            transfer(r, e["bytes"].as_u64().context("Unknown size")?, |chunk| {
                                hash.update(chunk);
                                Ok(())
                            })
                        })
                        .is_ok()
                        && e["sha256"] == format!("{:x}", hash.finalize());
                    if !valid {
                        changed.push(path.to_owned())
                    }
                } else {
                    unknown.push(path.to_owned())
                }
            }
            let Some(next) = v["nextCursor"].as_str().filter(|s| !s.is_empty()) else {
                break;
            };
            ensure!(cursors.insert(next.to_owned()), "Repeated report cursor");
            cursor = Some(next.to_owned());
        }
        let q = self.json(
            self.request(Method::GET, "queues/integrityCheck")?,
            "job.read",
        )?;
        let db = self.json(
            self.request(Method::GET, "admin/database-backups")?,
            "maintenance",
        )?;
        let storage = self.json(self.request(Method::GET, "server/storage")?, "server.read")?;
        let cfg = self.json(
            self.request(Method::GET, "system-config")?,
            "systemConfig.read",
        )?;
        let checks = &cfg["integrityChecks"];
        let enabled = ["checksumFiles", "missingFiles", "untrackedFiles"]
            .iter()
            .all(|k| checks[*k]["enabled"] == true);
        let backup = &cfg["backup"]["database"];
        let fresh = db["backups"][0]["filename"]
            .as_str()
            .is_some_and(database_current);
        let ready = enabled
            && fresh
            && backup["enabled"] == true
            && db["backups"][0]["filesize"].as_u64().unwrap_or(0) > 0
            && q["isPaused"] == false
            && q["statistics"]["failed"] == 0;
        let ok = unknown.is_empty()
            && changed.is_empty()
            && counts["untracked_file"] == paths.len()
            && counts["missing_file"] == 0
            && counts["checksum_mismatch"] == 0
            && ready
            && storage["diskAvailableRaw"].as_u64().unwrap_or(0) > 20 * 1024 * MIB;
        let status = json!({"ok":ok,"counts":counts,"changedUntracked":changed,"dbCurrent":fresh,"newUntracked":unknown,"knownRemaining":paths.intersection(&known).count(),
      "integrityJobs":q["statistics"],"checksEnabled":enabled,"dbAuto":backup["enabled"],"dbLatest":db["backups"][0]["filename"],"freeBytes":storage["diskAvailableRaw"]});
        save_new(
            &dir.join(format!("{stamp}.health.json")),
            &serde_json::to_vec_pretty(&status)?,
        )?;
        println!(
            "integrity {counts} new={} changed={} ok={ok}",
            unknown.len(),
            changed.len()
        );
        ensure!(ok, "Check Immich integrity or backup status");
        Ok(())
    }
}
