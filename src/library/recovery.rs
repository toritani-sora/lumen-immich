//! Local copies are scoped by server, account, asset and full checksum. Never
//! replace a remote object or treat a camera timestamp as proof of identity.
use super::*;
use lumen_immich::verify_original;

impl Studio {
    pub(crate) fn recovery_path(&self, p: &V) -> Result<PathBuf> {
        let id = text(p, "id");
        ensure!(
            id.len() == 65
                && id.starts_with('i')
                && id.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit),
            "写真の識別情報が無効です。"
        );
        let digest = hash(text(p, "checksum"));
        let ext = extension(text(p, "name"));
        Ok(self
            .home
            .join("recovered")
            .join(format!("{id}-{digest}.{ext}")))
    }

    pub fn recover_original(&self, id: &str, upload: &Path) -> Result<V> {
        let p = self.photo(id)?;
        self.matching(&p)?;
        let expected = text(&p, "checksum");
        verify_original(upload, expected)?;
        let path = self.recovery_path(&p)?;
        let _guard = self.downloads.lock();
        let current = self.photo(id)?;
        ensure!(
            current["checksum"] == p["checksum"] && current["file"] == p["file"],
            "写真情報が変わりました。開き直してください。"
        );
        self.matching(&current)?;
        // The file is already fully streamed into a private temp directory on
        // this volume. An atomic link cannot overwrite an existing recovery.
        fs::create_dir_all(self.home.join("recovered"))?;
        match fs::hard_link(upload, &path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                verify_original(&path, expected)?
            }
            Err(e) => return Err(e.into()),
        }
        Ok(json!({"id":id,"recovered":true}))
    }

    /// Only used on request after a failed download. A local shoot can have
    /// a different filename from a mobile export. Show as a separate record.
    pub fn alternatives(&self, p: &V) -> Result<V> {
        self.matching(p)?;
        let Some(second) = second(p) else {
            return Ok(json!([]));
        };
        let db = self.db.lock();
        let mut query = db.prepare(
            "SELECT info FROM photos WHERE scope='local'
            AND CAST(strftime('%s', json_extract(info,'$.date')) AS INTEGER) BETWEEN ? AND ?",
        )?;
        let mut matches = vec![];
        for row in query.query_map([second - 1, second + 1], |r| r.get::<_, V>(0))? {
            let q = row?;
            if same_exposure(p, &q) && self.photos.join(text(&q, "file")).is_file() {
                matches.push(json!({"id":q["id"],"name":q["name"]}));
                if matches.len() == 5 {
                    break;
                }
            }
        }
        Ok(V::Array(matches))
    }
}
fn second(p: &V) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text(p, "date"))
        .ok()
        .map(|t| t.timestamp())
}
fn same_exposure(p: &V, q: &V) -> bool {
    let x = &p["exif"];
    let y = &q["exif"];
    let model = text(x, "model").trim().to_uppercase();
    let close = |a: &V, b: &V| matches!((a.as_f64(),b.as_f64()),(Some(i),Some(j)) if i>0.0 && (i-j).abs()<0.01);
    q["raw"] == true
        && second(p).is_some()
        && second(p) == second(q)
        && !model.is_empty()
        && text(y, "camera").to_uppercase().ends_with(&model)
        && close(&x["iso"], &y["iso"])
        && close(&x["fNumber"], &y["aperture"])
        && close(&x["focalLength"], &y["focal_mm"])
        && !text(x, "exposureTime").is_empty()
        && x["exposureTime"] == y["shutter"]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn candidates_require_camera_time_and_exposure() {
        let p = json!({"date":"2020-01-02T03:00:00Z","exif":{"model":"Test1","iso":200,"fNumber":8,"focalLength":55,"exposureTime":"1/125"}});
        let mut q = json!({"date":"2020-01-02T12:00:00.998+09:00","raw":true,"exif":{"camera":"Brand TEST1","iso":200,"aperture":8.0,"focal_mm":55.0,"shutter":"1/125"}});
        assert!(same_exposure(&p, &q));
        q["exif"]["iso"] = json!(100);
        assert!(!same_exposure(&p, &q));
        q["exif"]["iso"] = json!(200);
        q["date"] = json!("2020-01-02T03:00:01Z");
        assert!(!same_exposure(&p, &q));
        assert!(!same_exposure(&V::Null, &V::Null));
    }
}
