use super::*;
use flate2::read::MultiGzDecoder;
use zeroize::Zeroizing;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

fn check_dump(bytes: &[u8]) -> Result<()> {
    ensure!(bytes.starts_with(&[0x1f, 0x8b]));
    let mut decoder = MultiGzDecoder::new(bytes).take(16 * 1024 * MIB);
    let len = std::io::copy(&mut decoder, &mut std::io::sink())?;
    ensure!(len > 0 && len < 16 * 1024 * MIB);
    Ok(())
}
/// Only an explicit offline export writes a plaintext archive. Refuse to replace any file.
pub fn export_database(source: &Path, target: &Path) -> Result<()> {
    ensure!(
        source.extension().is_some_and(|t| t == "dpapi")
            && target
                .file_name()
                .is_some_and(|s| s.to_string_lossy().ends_with(".sql.gz"))
    );
    ensure!(!target.try_exists()? && target.is_absolute() && source.is_absolute());
    let meta = fs::symlink_metadata(source)?;
    ensure!(meta.is_file() && daily::regular(&meta) && meta.len() <= 520 * MIB);
    let plain = decrypt_local(&fs::read(source)?)?;
    check_dump(&plain)?;
    save_new(target, &plain)
}
pub(super) fn verify_db_file(p: &Path) -> Result<()> {
    ensure!(fs::symlink_metadata(p)?.is_file());
    let data = decrypt_local(&fs::read(p)?)?;
    check_dump(&data)
}
/// Reuse an older snapshot only after checking the stored bytes against today's index.
fn same_sidecars(dir: &Path, index: &[Value]) -> Result<bool> {
    let old = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter(|x| {
            x.file_name().to_string_lossy().ends_with("-verified.zip")
                && x.file_type().is_ok_and(|t| t.is_file())
        })
        .map(|x| x.path())
        .max();
    let Some(old) = old else { return Ok(false) };
    let mut backup = ZipArchive::new(fs::File::open(old)?)?;
    if backup.len() != index.len() + 1 {
        return Ok(false);
    }
    let mut data = Vec::new();
    backup
        .by_name("index.json")?
        .take(128 * MIB)
        .read_to_end(&mut data)?;
    let old_manifest: Value = serde_json::from_slice(&data)?;
    let by_name = index
        .iter()
        .map(|v| (v["local"].as_str().unwrap_or(""), v))
        .collect::<BTreeMap<_, _>>();
    let mut seen = BTreeSet::new();
    let old_files = old_manifest["files"].as_array().context("archive index")?;
    if old_files.len() != index.len() {
        return Ok(false);
    }
    for entry in old_files {
        let local = field(entry, "local")?;
        if !seen.insert(local) || by_name.get(local) != Some(&entry) {
            return Ok(false);
        }
        let mut reader = backup.by_name(local)?;
        if reader.size() > 16 * MIB || entry["bytes"] != reader.size() {
            return Ok(false);
        }
        let mut hash = Sha256::new();
        std::io::copy(&mut reader, &mut hash)?;
        if field(entry, "sha256")? != format!("{:x}", hash.finalize()) {
            return Ok(false);
        }
    }
    Ok(true)
}
impl ImmichClient {
    pub(super) fn backup_database(&self, root: &Path) -> Result<()> {
        let dir = directory(root, "database")?;
        let listing = self.json(
            self.request(Method::GET, "admin/database-backups")?,
            "maintenance",
        )?;
        let current = &listing["backups"][0];
        let name = field(current, "filename")?;
        let len = current["filesize"]
            .as_u64()
            .context("missing database size")?;
        ensure!(
            (1..=512 * MIB).contains(&len)
                && name.ends_with(".sql.gz")
                && name.len() <= 160
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
            "Unexpected database entry"
        );
        let path = dir.join(format!("snapshot-{name}.dpapi"));
        if path.try_exists()? {
            verify_db_file(&path)?;
            println!("DB verified (existing)");
            return Ok(());
        }
        let resp = self.send(
            self.request(Method::GET, &format!("admin/database-backups/{name}"))?
                .timeout(Duration::from_secs(240)),
            "backup.download",
        )?;
        let data = Zeroizing::new(body(resp, len)?);
        ensure!(data.len() as u64 == len);
        check_dump(&data)?;
        let protected = encrypt_local(&data)?;
        save_new(&path, &protected)?;
        ensure!(decrypt_local(&fs::read(&path)?)?[..] == data[..]);
        println!("DB {len} bytes, gzip and protected copy verified");
        Ok(())
    }
    fn sidecars(&self, v: &Value) -> Result<Vec<(String, Vec<u8>, Value)>> {
        let id = response_id(v)?;
        let a = self.json(
            self.request(
                Method::GET,
                &format!("asset-files?assetId={id}&type=sidecar"),
            )?,
            "assetFile.read",
        )?;
        let mut list = Vec::new();
        for entry in a.as_array().context("sidecars")? {
            let fid = response_id(entry)?;
            ensure!(entry["type"] == "sidecar");
            let request = self.request(Method::GET, &format!("asset-files/{fid}/download"))?;
            let data = body(self.send(request, "assetFile.download")?, 16 * MIB)?;
            let key = format!("xmp/{id}-{fid}.xmp");
            let sha = format!("{:x}", Sha256::digest(&data));
            let item = json!({"id":id,"fileId":fid,"path":field(entry,"path")?,"local":key,"bytes":data.len(),"sha256":sha});
            list.push((key, data, item));
        }
        Ok(list)
    }
    pub(super) fn backup_sidecars(&self, root: &Path, rows: &[Value], name: &str) -> Result<()> {
        let dir = directory(root, "sidecars")?;
        let mut temp = NamedTempFile::new_in(&dir)?;
        let mut z = ZipWriter::new(temp.as_file_mut());
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let next = AtomicUsize::new(0);
        let mut index = Vec::new();
        let mut failures = Vec::new();
        let start = std::time::Instant::now();
        std::thread::scope(|s| -> Result<()> {
            let (tx, rx) = std::sync::mpsc::sync_channel(8);
            for _ in 0..4 {
                let tx = tx.clone();
                let next = &next;
                s.spawn(move || {
                    while let Some(v) = rows.get(next.fetch_add(1, Relaxed)) {
                        let mut result = self.sidecars(v);
                        if result.is_err() {
                            std::thread::sleep(Duration::from_millis(1000));
                            result = self.sidecars(v);
                        }
                        if tx.send((v["id"].clone(), result)).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(tx);
            for (i, (id, result)) in rx.into_iter().enumerate() {
                match result {
                    Ok(items) => {
                        for (key, bytes, info) in items {
                            z.start_file(key, opts)?;
                            z.write_all(&bytes)?;
                            index.push(info);
                        }
                    }
                    Err(_) => failures.push(id),
                }
                if (i + 1) % 2000 == 0 || i + 1 == rows.len() {
                    println!(
                        "checked={} XMP={} failed={} elapsed={}s",
                        i + 1,
                        index.len(),
                        failures.len(),
                        start.elapsed().as_secs()
                    )
                }
            }
            Ok(())
        })?;
        let manifest = serde_json::to_vec_pretty(
            &json!({"checked":rows.len(),"failed":failures,"files":index}),
        )?;
        z.start_file("index.json", opts)?;
        z.write_all(&manifest)?;
        z.finish()?.sync_all()?;
        {
            let mut saved = ZipArchive::new(fs::File::open(temp.path())?)?;
            ensure!(saved.len() == index.len() + 1);
            for (i, info) in index.iter().enumerate() {
                let mut file = saved.by_index(i)?;
                ensure!(file.name() == field(info, "local")? && info["bytes"] == file.size());
                let mut hash = Sha256::new();
                std::io::copy(&mut file, &mut hash)?;
                ensure!(format!("{:x}", hash.finalize()) == field(info, "sha256")?);
            }
            let mut bytes = Vec::new();
            saved.by_name("index.json")?.read_to_end(&mut bytes)?;
            ensure!(bytes == manifest);
        }
        let suffix = if failures.is_empty() {
            "verified"
        } else {
            "incomplete"
        };
        if !failures.is_empty() || !same_sidecars(&dir, &index).unwrap_or(false) {
            temp.persist_noclobber(dir.join(format!("{name}-{suffix}.zip")))?;
        }
        ensure!(failures.is_empty(), "XMP backup incomplete");
        println!("All {} XMP files verified", index.len());
        Ok(())
    }
}
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn protected_archive_export_is_explicit_and_does_not_replace_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(b"-- synthetic database test\n")?;
        let bytes = z.finish()?;
        let source = dir.path().join("test.sql.gz.dpapi");
        let target = dir.path().join("restored.sql.gz");
        save_new(&source, &encrypt_local(&bytes)?)?;
        verify_db_file(&source)?;
        export_database(&source, &target)?;
        ensure!(fs::read(&target)? == bytes);
        ensure!(export_database(&source, &target).is_err());
        ensure!(check_dump(&bytes[..bytes.len() - 2]).is_err());
        Ok(())
    }
}
