use crate::{error, invalid, response_id, valid_id, ImmichClient};
use anyhow::Result;
use reqwest::Method;
use serde_json::{json, Value};

pub const RAW_EXTS: &[&str] = &[
    ".3fr", ".ari", ".arw", ".bay", ".bmq", ".cap", ".cine", ".cr2", ".cr3", ".crw", ".cs1",
    ".dc2", ".dcr", ".dng", ".drf", ".eip", ".erf", ".fff", ".gpr", ".iiq", ".k25", ".kc2", ".kdc",
    ".mdc", ".mef", ".mos", ".mrw", ".nef", ".nrw", ".orf", ".pef", ".ptx", ".pxn", ".r3d", ".raf",
    ".raw", ".rw2", ".rwl", ".rwz", ".sr2", ".srf", ".srw", ".x3f",
];

/// Accepts a file name or a bare suffix with or without its leading dot.
pub fn is_raw(name: &str) -> bool {
    let ext = name.rsplit('.').next().unwrap_or_default();
    RAW_EXTS
        .iter()
        .any(|entry| entry[1..].eq_ignore_ascii_case(ext))
}

/// Library filters that only the server can apply.
#[derive(Default)]
pub struct Narrow {
    /// Photos that belong to no album.
    pub no_album: bool,
    /// An Immich tag id, or empty.
    pub tag: String,
}

/// Changes whenever Immich makes a new thumbnail: its thumbhash, else the
/// asset's update time. Lumen reloads a thumbnail it holds when this changes.
fn thumb_version(src: &Value) -> String {
    [&src["thumbhash"], &src["updatedAt"]]
        .into_iter()
        .filter_map(Value::as_str)
        .find(|s| !s.is_empty() && s.len() <= 256)
        .unwrap_or_default()
        .to_owned()
}

fn asset(src: &Value) -> Result<Value> {
    if src["type"] != "IMAGE" {
        return Err(error(422, "この項目は写真として開けません。"));
    }
    let id = response_id(src)?;
    let name = src["originalFileName"]
        .as_str()
        .and_then(|s| s.rsplit(['/', '\\']).next())
        .filter(|s| !s.is_empty())
        .unwrap_or(id);
    let exif = match &src["exifInfo"] {
        Value::Null => json!({}),
        v if v.is_object() => v.clone(),
        _ => return Err(invalid()),
    };
    let date = [
        &src["fileCreatedAt"],
        &exif["dateTimeOriginal"],
        &src["localDateTime"],
    ]
    .into_iter()
    .filter_map(Value::as_str)
    .find(|s| !s.is_empty())
    .unwrap_or_default();
    let dim = |k: &str, alt: &str| {
        src[k]
            .as_u64()
            .filter(|v| *v > 0)
            .or_else(|| exif[alt].as_u64())
            .unwrap_or(0)
    };
    // Names of recognized people (withPeople). Unnamed faces are left out.
    let people: Vec<&str> = src["people"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| p["name"].as_str())
                .map(str::trim)
                .filter(|n| !n.is_empty() && n.chars().count() <= 200)
                .take(64)
                .collect()
        })
        .unwrap_or_default();
    Ok(json!({
        "id": id, "name": name, "raw": is_raw(name), "date":date, "favorite":src["isFavorite"] == true,
        "people": people,
        "width":dim("width","exifImageWidth"), "height":dim("height","exifImageHeight"),
        "exif":exif, "checksum":src["checksum"].as_str().unwrap_or_default(),
        "offline":src["isOffline"]==true, "trashed":src["isTrashed"]==true,
        "thumb": thumb_version(src),
    }))
}

impl ImmichClient {
    /// Validate a key with the same asset.read permission used by normal browsing.
    pub fn test(&self) -> Result<()> {
        self.search(1, 1, "", false, "", false, &Narrow::default()).map(|_| ())
    }

    /// Tags for the library filter. Needs tag.read; callers treat a failure as "no tags".
    pub fn tags(&self) -> Result<Value> {
        let data = self.json(self.request(Method::GET, "tags")?, "tag.read")?;
        let mut tags = Vec::new();
        for t in data.as_array().ok_or_else(invalid)?.iter().take(20_000) {
            let name = t["value"].as_str().or_else(|| t["name"].as_str()).unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            tags.push(json!({"id": response_id(t)?, "name": name}));
        }
        Ok(Value::Array(tags))
    }

    pub fn albums(&self) -> Result<Value> {
        let data = self.json(self.request(Method::GET, "albums")?, "album.read")?;
        let mut albums = Vec::new();
        for a in data.as_array().ok_or_else(invalid)? {
            albums.push(json!({
                "id": response_id(a)?, "name": a["albumName"].as_str().unwrap_or_default(),
                "count":a["assetCount"], "cover":a["albumThumbnailAssetId"]
            }));
        }
        Ok(Value::Array(albums))
    }

    pub fn info(&self, id: &str) -> Result<Value> {
        let data = self.json(
            self.request(Method::GET, &format!("assets/{}", valid_id(id)?))?,
            "asset.read",
        )?;
        if data["id"] != id {
            return Err(invalid());
        }
        asset(&data)
    }

    /// Query metadata directly, avoiding the removed v2 album.assets response.
    /// v3.2+ supports grouped extension filters and requires cursor pagination
    /// when they are used. Cursors belong to one account and query at a time.
    pub fn search(
        &self,
        mut page: u32,
        size: u32,
        query: &str,
        favorite: bool,
        album: &str,
        raw: bool,
        narrow: &Narrow,
    ) -> Result<Value> {
        if !(1..=10_000_000).contains(&page) || !(1..=1000).contains(&size) {
            return Err(error(400, "検索のページまたは件数が無効です。"));
        }
        if query.chars().count() > 1024 {
            return Err(error(400, "検索文字列をご確認ください。"));
        }
        let query = query.trim();
        if !album.is_empty() {
            valid_id(album)?;
        }
        if !narrow.tag.is_empty() {
            valid_id(&narrow.tag)?;
        }
        // An album view already limits the list to one album.
        let no_album = narrow.no_album && album.is_empty();
        let advanced = (raw || !album.is_empty() || no_album || !narrow.tag.is_empty())
            && self.version()? >= (3, 2);
        let mut params = json!({"size":size, "withExif":true, "withStacked":true, "withPeople":true});
        let cache_key =
            |p| json!([p, size, query, favorite, album, raw, no_album, narrow.tag]).to_string();
        if advanced {
            let mut filters = json!({"type":{"eq":"IMAGE"}});
            if album.is_empty() {
                filters["visibility"] = json!({"eq":"timeline"});
            }
            if favorite {
                filters["isFavorite"] = json!({"eq":true});
            }
            if !album.is_empty() {
                filters["albumIds"] = json!({"any":[album]});
            }
            if !query.is_empty() {
                filters["originalFileName"] = json!({"like":query});
            }
            if no_album {
                filters["hasAlbums"] = json!({"eq":false});
            }
            if !narrow.tag.is_empty() {
                filters["tagIds"] = json!({"any":[narrow.tag]});
            }
            if raw {
                filters["or"] = Value::Array(
                    RAW_EXTS
                        .iter()
                        .map(|e| json!({"originalFileName":{"endsWith":e}}))
                        .collect(),
                );
            }
            params["filter"] = filters;
            if page > 1 {
                let key = cache_key(page);
                let cursors = self.inner.cursors.lock().map_err(|_| invalid())?;
                let cursor = cursors.iter().rev().find(|(k,_)| *k == key)
                    .ok_or_else(|| error(409, "検索結果の有効期限が切れました。最初のページから再読み込みしてください。"))?;
                params["cursor"] = Value::String(cursor.1.clone());
            }
        } else {
            params["type"] = json!("IMAGE");
            if album.is_empty() {
                params["visibility"] = json!("timeline");
            }
            params["page"] = json!(page);
            params["order"] = json!("desc");
            if favorite {
                params["isFavorite"] = json!(true);
            }
            if !album.is_empty() {
                params["albumIds"] = json!([album]);
            }
            if !query.is_empty() {
                params["originalFileName"] = json!(query);
            }
            if no_album {
                params["isNotInAlbum"] = json!(true);
            }
            if !narrow.tag.is_empty() {
                params["tagIds"] = json!([narrow.tag]);
            }
        }

        // Scan a bounded number of blank pages for old servers with no RAW filter.
        let mut remaining = 10;
        loop {
            let req = self.request(Method::POST, "search/metadata")?.json(&params);
            let response = self.json(req, "asset.read")?;
            let assets = &response["assets"];
            let mut items = Vec::new();
            for src in assets["items"].as_array().ok_or_else(invalid)? {
                if src["type"] != "IMAGE" || src["isTrashed"] == true {
                    continue;
                }
                let item = asset(src)?;
                if !raw || item["raw"] == true {
                    items.push(item);
                }
            }
            let has_next = if advanced {
                match &assets["nextCursor"] {
                    Value::Null => false,
                    Value::String(s) if s.is_empty() => false,
                    Value::String(s) if s.len() <= 8192 => {
                        let mut cursors = self.inner.cursors.lock().map_err(|_| invalid())?;
                        cursors.push_back((cache_key(page + 1), s.clone()));
                        if cursors.len() > 1024 {
                            cursors.pop_front();
                        }
                        true
                    }
                    _ => return Err(invalid()),
                }
            } else {
                !assets["nextPage"].is_null() && assets["nextPage"] != ""
            };
            remaining -= 1;
            if !advanced && raw && has_next && items.is_empty() && remaining > 0 {
                page += 1;
                params["page"] = json!(page);
                continue;
            }
            // Several releases populate total with the page size only.
            let minimum =
                u64::from(page - 1) * u64::from(size) + items.len() as u64 + u64::from(has_next);
            let total = assets["total"]
                .as_u64()
                .filter(|n| *n >= minimum && (!raw || advanced));
            return Ok(json!({"items":items,"next":has_next.then_some(page + 1),"total":total}));
        }
    }
}
