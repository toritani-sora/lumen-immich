use crate::{
    body, config::temp_file, error, invalid, response_id, transfer, valid_id, ImmichClient, MIB,
};
use anyhow::Result;
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::{SecondsFormat, Utc};
use reqwest::{
    blocking::multipart::{Form, Part},
    header::CONTENT_TYPE,
    Method,
};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

const EDITS_KEY: &str = "lumen-v1";

/// Reject malformed editor settings and object keys unsafe for browser merges.
fn validate_settings(payload: &Value) -> Result<()> {
    fn valid(value: &Value, depth: u8) -> bool {
        if depth > 48 {
            return false;
        }
        match value {
            Value::Object(map) => map.iter().all(|(k, v)| {
                !matches!(k.as_str(), "__proto__" | "prototype" | "constructor")
                    && valid(v, depth + 1)
            }),
            Value::Array(list) => list.iter().all(|v| valid(v, depth + 1)),
            _ => true,
        }
    }
    if !payload.is_object()
        || !valid(payload, 0)
        || ["edits", "marks"]
            .iter()
            .any(|k| payload.get(k).is_some_and(|v| !v.is_object()))
        || ["checksum", "savedAt"]
            .iter()
            .any(|k| payload.get(k).is_some_and(|v| !v.is_string()))
        || payload
            .get("versions")
            .is_some_and(|v| !v.as_array().is_some_and(|a| a.iter().all(Value::is_object)))
        || payload.to_string().len() > 8_000_000
    {
        return Err(error(422, "現像設定のサイズまたは形式が無効です。"));
    }
    Ok(())
}

fn digest_matches(digest: &sha1::digest::Output<Sha1>, expected: &str) -> bool {
    expected == STANDARD.encode(digest) || expected.eq_ignore_ascii_case(&format!("{digest:x}"))
}

/// Verify the original bytes, never the asset name, dimensions or a derived JPEG.
pub fn verify_original(path: &Path, expected: &str) -> Result<()> {
    if expected.is_empty() {
        return Err(error(
            422,
            "Immich に原本のチェックサムがなく、照合できません。",
        ));
    }
    let mut file = File::open(path)?;
    let mut hash = Sha1::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    if !digest_matches(&hash.finalize(), expected) {
        return Err(error(
            422,
            "Immich の原本と内容が一致しません。別の RAW は「追加」から PC の写真として開けます。",
        ));
    }
    Ok(())
}

fn missing(e: &anyhow::Error) -> bool {
    e.downcast_ref::<crate::ImmichError>()
        .is_some_and(|e| matches!(e.status_code, 404 | 410))
}

impl ImmichClient {
    fn original_error(&self, id: &str, e: anyhow::Error) -> anyhow::Error {
        if !missing(&e) {
            return e;
        }
        // The media route can report a missing file for an otherwise readable
        // catalog entry. Do not infer deletion or expose a server filesystem path.
        let msg = match self.info(id) {
            Ok(a) if a["trashed"]==true => "Immich のゴミ箱にある写真です。復元後に原本を再取得してください。",
            Ok(a) if a["offline"]==true => "Immich で原本がオフラインです。サーバーの保存先を接続し直してください。",
            Ok(_) => "Immich に写真の情報はありますが、原本を読み出せません（404）。サーバーの保存先と読み取り権限を確認してください。",
            Err(other) if missing(&other) => "Immich に写真の登録と原本が見つかりません。一覧を更新し、ゴミ箱を確認してください。",
            Err(_) => "Immich から原本を取得できません（404）。写真の登録状態とアクセス権を確認してください。",
        };
        error(404, msg)
    }
    pub fn thumbnail(&self, id: &str, preview: bool) -> Result<(Vec<u8>, String)> {
        let size = if preview { "preview" } else { "thumbnail" };
        let path = format!(
            "assets/{}/thumbnail?size={size}&edited=false",
            valid_id(id)?
        );
        let image = body(
            self.send(self.request(Method::GET, &path)?, "asset.view")
                .map_err(|e| {
                    if !missing(&e) {
                        e
                    } else if preview {
                        error(404, "Immich のプレビューを取得できません。")
                    } else {
                        error(404, "Immich のサムネイルを取得できません。")
                    }
                })?,
            64 * MIB,
        )?;
        // Never reflect an upstream HTML page or active SVG under our local origin.
        let mime = if image.starts_with(b"\xff\xd8\xff") {
            "image/jpeg"
        } else if image.starts_with(b"RIFF") && image.get(8..12) == Some(b"WEBP") {
            "image/webp"
        } else if image.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else if image.get(4..12) == Some(b"ftypavif") {
            "image/avif"
        } else if image.starts_with(b"\xff\x0a")
            || image.starts_with(b"\0\0\0\x0cJXL \r\n\x87\x0a")
        {
            // Immich 4 recommends JPEG XL previews. Lumen converts them.
            "image/jxl"
        } else {
            return Err(error(
                502,
                "Immich から有効なプレビュー画像が返りませんでした。",
            ));
        };
        Ok((image, mime.to_owned()))
    }

    /// Stream the unedited original into a sibling file. Only an intact transfer
    /// can become visible at the cache path. Immich checksums are SHA-1.
    pub fn download(&self, id: &str, dest: &Path, checksum: Option<&str>) -> Result<PathBuf> {
        let path = format!("assets/{}/original?edited=false", valid_id(id)?);
        let req = self
            .request(Method::GET, &path)?
            .timeout(std::time::Duration::from_secs(900));
        let response = self
            .send(req, "asset.download")
            .map_err(|e| self.original_error(id, e))?;
        let mime = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if ["text/", "application/json", "image/svg"]
            .iter()
            .any(|m| mime.starts_with(m))
        {
            return Err(invalid());
        }
        let failed = || {
            error(
                500,
                "元画像を保存できません。空き容量と保存先をご確認ください。",
            )
        };
        let mut out = temp_file(dest).map_err(|_| failed())?;
        let expected = checksum.filter(|c| !c.is_empty());
        let mut sha1 = Sha1::new();
        transfer(response, 2048 * MIB, |chunk| {
            out.write_all(chunk).map_err(|_| failed())?;
            if expected.is_some() {
                sha1.update(chunk);
            }
            Ok(())
        })?;
        if let Some(expected) = expected {
            let digest = sha1.finalize();
            if !digest_matches(&digest, expected) {
                return Err(error(
                    502,
                    "元画像のチェックサムが一致しません。写真を再読み込みしてください。",
                ));
            }
        }
        out.persist(dest).map_err(|_| failed())?;
        Ok(dest.to_owned())
    }

    fn update(&self, id: &str, fields: Value) -> Result<()> {
        let path = format!("assets/{}", valid_id(id)?);
        let method = if self.version()?.0 >= 4 {
            Method::PATCH
        } else {
            Method::PUT
        };
        self.json(self.request(method, &path)?.json(&fields), "asset.update")?;
        Ok(())
    }

    pub fn favorite(&self, id: &str, value: bool) -> Result<()> {
        self.update(id, json!({"isFavorite":value}))
    }

    pub fn rating(&self, id: &str, value: u8) -> Result<()> {
        if value > 5 {
            return Err(error(400, "評価は 0〜5 の整数で指定してください。"));
        }
        self.update(id, json!({"rating":value}))
    }

    /// Upsert only our own metadata entry, leaving originals and Immich edits intact.
    pub fn save_edits(&self, id: &str, payload: &Value) -> Result<()> {
        let path = format!("assets/{}/metadata", valid_id(id)?);
        validate_settings(payload)?;
        let data = json!({"items":[{"key":EDITS_KEY,"value":payload}]});
        let response = self.json(
            self.request(Method::PUT, &path)?.json(&data),
            "asset.update",
        )?;
        let confirmed = response.as_array().is_some_and(|rows| {
            rows.iter()
                .any(|r| r["key"] == EDITS_KEY && &r["value"] == payload)
        });
        if !confirmed {
            return Err(error(
                502,
                "Immich に保存した現像設定を確認できませんでした。",
            ));
        }
        Ok(())
    }

    pub fn load_edits(&self, id: &str) -> Result<Option<Value>> {
        let path = format!("assets/{}/metadata", valid_id(id)?);
        // The list endpoint distinguishes absent metadata from a rejected request.
        let mut response = self.json(self.request(Method::GET, &path)?, "asset.read")?;
        for row in response.as_array_mut().ok_or_else(invalid)? {
            if !row.is_object() {
                return Err(invalid());
            }
            if row["key"] == EDITS_KEY {
                validate_settings(&row["value"])?;
                return Ok(Some(row["value"].take()));
            }
        }
        Ok(None)
    }

    fn add_to_album(&self, album: &str, id: &str) -> Result<()> {
        let req = self
            .request(Method::PUT, &format!("albums/{album}/assets"))?
            .json(&json!({"ids":[id]}));
        let result = self.json(req, "albumAsset.create")?;
        let added = result.as_array().is_some_and(|rows| {
            rows.iter()
                .any(|r| r["id"] == id && (r["success"] == true || r["error"] == "duplicate"))
        });
        if !added {
            return Err(error(403, "アルバムの編集権限をご確認ください。"));
        }
        Ok(())
    }

    /// Upload a new asset only. If album insertion fails the copy is still on
    /// the server, so return its ID and a warning instead of repeating the upload.
    pub fn upload(
        &self,
        path: &Path,
        album: &str,
        filename: Option<&str>,
        created_at: Option<&str>,
    ) -> Result<Value> {
        if !album.is_empty() {
            valid_id(album)?;
        }
        let name = filename
            .filter(|s| !s.is_empty())
            .or_else(|| path.file_name()?.to_str())
            .unwrap_or_default();
        if name.is_empty()
            || name
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '"'))
        {
            return Err(error(400, "書き出しファイル名が無効です。"));
        }
        let mime = match name
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "jpg" | "jpeg" => "image/jpeg",
            "png" => "image/png",
            "tif" | "tiff" => "image/tiff",
            "webp" => "image/webp",
            "avif" => "image/avif",
            "heif" | "heic" => "image/heif",
            _ => "application/octet-stream",
        };
        let failed = || error(500, "書き出した画像を読み込めません。");
        let file = File::open(path).map_err(|_| failed())?;
        let length = file.metadata().map_err(|_| failed())?.len();
        let part = Part::reader_with_length(file, length)
            .file_name(name.to_owned())
            .mime_str(mime)
            .map_err(|_| failed())?;
        let now = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        let created = created_at
            .filter(|s| !s.is_empty())
            .unwrap_or(&now)
            .to_owned();
        let mut form = Form::new()
            .text("fileCreatedAt", created)
            .text("fileModifiedAt", now)
            .text("filename", name.to_owned());
        if self.version()?.0 < 3 {
            form = form
                .text("deviceId", "Lumen")
                .text("deviceAssetId", Uuid::new_v4().to_string());
        }
        let req = self
            .request(Method::POST, "assets")?
            .multipart(form.part("assetData", part))
            .timeout(std::time::Duration::from_secs(900));
        let result = self.json(req, "asset.upload")?;
        let id = response_id(&result)?;
        if !matches!(result["status"].as_str(), Some("created" | "duplicate")) {
            return Err(invalid());
        }
        let warning = if album.is_empty() {
            None
        } else {
            self.add_to_album(album, id)
                .err()
                .map(|e| format!("写真は Immich にありますが、アルバムへの追加に失敗しました。{e}"))
        };
        Ok(json!({"id":id,"status":result["status"],"warning":warning}))
    }
}
