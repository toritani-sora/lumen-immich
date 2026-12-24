mod facets;
mod palettes;
mod paste;
mod recovery;
mod workspaces;
use crate::{fail, photo::RenderCache, text};
use anyhow::{Context, Result, ensure};
use lumen_immich::{ImmichClient, Narrow, clear_config, is_raw, load_config, save_config};
use parking_lot::{Mutex, RwLock};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::{BufReader, Read},
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

const RAW_MODEL: &str = "lumen-raw.onnx";
pub struct Studio {
    pub root: PathBuf,
    pub home: PathBuf,
    pub cache: PathBuf,
    pub photos: PathBuf,
    pub render: Mutex<RenderCache>,
    /// Frames while a control moves never wait for an exact render.
    pub live_render: Mutex<RenderCache>,
    /// Developed photos placed by image layers: key, frame.
    pub layer_sources: Mutex<Vec<(String, lumen_engine::Rgb16Image)>>,
    pub progress: Mutex<HashMap<String, u8>>,
    /// The photo last cleaned of noise, small enough for live frames.
    pub(crate) cleaned: Mutex<Option<crate::photo::Cleaned>>,
    /// The photo whose noise is being removed for the editor, and its stop signal.
    pub(crate) cleaning: Mutex<Option<(String, Arc<AtomicBool>)>>,
    pub(crate) downloads: Mutex<()>,
    db: Mutex<Connection>,
    connection: RwLock<(Option<ImmichClient>, String)>,
}
pub type App = Arc<Studio>;
pub type QueryMap = HashMap<String, String>;

pub fn hash(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes.as_ref()))
}

// Hash SQLite's exact JSON bytes, so display rounding, deserialization
// and API representation never introduce spurious revision mismatches.
fn revision(row: &rusqlite::Row<'_>) -> rusqlite::Result<String> {
    let mut h = Sha256::new();
    for k in ["edits", "marks", "versions"] {
        let value = row.get_ref(k)?;
        let rusqlite::types::ValueRef::Text(bytes) = value else {
            return Err(rusqlite::Error::InvalidColumnType(
                row.as_ref().column_index(k)?,
                k.into(),
                value.data_type(),
            ));
        };
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    }
    Ok(format!("{:x}", h.finalize()))
}

/// Earlier masks, each with its own adjustments, open as adjustment layers
/// under any layers already there. The next save stores them as layers.
pub fn upgrade_masks(mut edits: V) -> V {
    if let Some(mut layers) = lumen_engine::layers_from_masks(&edits)
        && let Some(obj) = edits.as_object_mut()
    {
        obj.remove("masks");
        if let Some(V::Array(existing)) = obj.remove("layers") {
            layers.extend(existing);
        }
        layers.truncate(30);
        obj.insert("layers".into(), V::Array(layers));
    }
    edits
}

fn current_revision(db: &Connection, uid: &str) -> rusqlite::Result<String> {
    db.query_row(
        "SELECT edits,marks,versions FROM photos WHERE id=?",
        [uid],
        revision,
    )
}
pub fn extension(name: &str) -> String {
    let ext = Path::new(name)
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("");
    if ext.len() > 8 || ext.is_empty() || !ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return "img".into();
    }
    ext.to_ascii_lowercase()
}
pub fn valid_extension(ext: &str) -> bool {
    is_raw(&format!("photo.{ext}"))
        || matches!(
            ext,
            "jpg"
                | "jpeg"
                | "png"
                | "heic"
                | "heif"
                | "hif"
                | "tif"
                | "tiff"
                | "webp"
                | "avif"
                | "bmp"
                | "jxl"
                | "jfif"
        )
}
fn local_summary(info: &V, edits: bool, marks: V) -> V {
    let mut v = json!({"edited":edits, "rating":marks.get("rating").or_else(||info.pointer("/exif/rating")).and_then(V::as_u64).unwrap_or(0),
        "f":facets::facets(info, &marks), "marks":marks});
    for k in [
        "id", "name", "source", "width", "height", "raw", "date", "favorite", "thumb",
    ] {
        v[k] = info[k].clone()
    }
    v
}
fn samples(root: &Path, db: &Connection) -> Result<()> {
    let names = [
        "Alpine",
        "Lago",
        "Summit",
        "Evening",
        "Wildlife",
        "Mist",
        "",
        "Valley",
        "Journey",
        "Forest",
        "Starlight",
        "Ocean",
        "Meadow",
        "Nightfall",
        "Dunes",
        "Travel",
        "Orion",
        "",
        "Hills",
        "Camp",
        "LightCraft_Bracket",
    ];
    let entries = match fs::read_dir(root.join("samples")) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err.into()),
    };
    for entry in entries {
        let path = entry?.path();
        let file = path
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or_default();
        let Some((n, _)) = file.split_once('_') else {
            continue;
        };
        let Ok(i) = n.parse::<usize>() else { continue };
        let Some(title) = names.get(i) else { continue };
        let uid = format!("s{i:02}");
        let raw = is_raw(file);
        let (w, h) = image::image_dimensions(&path).unwrap_or_default();
        let item = json!({"id":uid,"name":format!("{title}.{}",extension(file)),"source":"sample","file":file,
            "date":"","raw":raw,"exif":{},"width":w,"height":h,"favorite":false});
        db.execute(
            "INSERT OR IGNORE INTO photos(id,scope,info) VALUES (?,'sample',?)",
            params![uid, item],
        )?;
    }
    Ok(())
}
/// Earlier versions saved the curve editor's untouched straight line as an
/// edit whenever a photo was shown, which marked it as edited. Remove those.
fn strip_straight_curves(db: &Connection) -> Result<()> {
    let rows: Vec<(String, String)> = db
        .prepare("SELECT id, edits FROM photos WHERE edits LIKE '%urve\":[[0.0,0.0],[1.0,1.0]]%'")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, edits) in rows {
        let Ok(mut edits) = serde_json::from_str::<V>(&edits) else {
            continue;
        };
        let Some(map) = edits.as_object_mut() else {
            continue;
        };
        let before = map.len();
        map.retain(|k, v| {
            !(matches!(
                k.as_str(),
                "curve" | "redCurve" | "greenCurve" | "blueCurve"
            ) && lumen_engine::active_curve(v).is_none())
        });
        if map.len() != before {
            db.execute(
                "UPDATE photos SET edits=? WHERE id=?",
                params![edits.to_string(), id],
            )?;
        }
    }
    Ok(())
}

impl Studio {
    pub fn init(root: PathBuf, home: PathBuf) -> Result<App> {
        let cache = home.join("cache");
        let photos = home.join("photos");
        fs::create_dir_all(&cache)?;
        fs::create_dir_all(&photos)?;
        let db = Connection::open(home.join("library.sqlite"))?;
        db.busy_timeout(std::time::Duration::from_secs(10))?;
        db.execute_batch("PRAGMA journal_mode=WAL;
            CREATE TABLE IF NOT EXISTS photos(id TEXT PRIMARY KEY,scope TEXT,info TEXT,edits TEXT DEFAULT '{}',marks TEXT DEFAULT '{}',versions TEXT DEFAULT '[]',updated REAL DEFAULT 0);
            CREATE INDEX IF NOT EXISTS photo_scope ON photos(scope);
            CREATE TABLE IF NOT EXISTS presets(name TEXT PRIMARY KEY,settings TEXT);
            CREATE TEMP TABLE paste_history(
                id TEXT PRIMARY KEY, scope TEXT NOT NULL, token TEXT NOT NULL,
                original TEXT NOT NULL, applied_hash TEXT NOT NULL
            );")?;
        samples(&root, &db)?;
        lumen_engine::raw_cleaner(
            &root.join("models").join(RAW_MODEL),
            &cache.join("raw-model"),
        );
        strip_straight_curves(&db)?;
        let result = load_config(&home.join("connection.dat")).and_then(|cred| {
            cred.map(|(url, key)| ImmichClient::new(&url, &key))
                .transpose()
        });
        let connection = match result {
            Ok(c) => (c, String::new()),
            Err(e) => (None, e.to_string()),
        };
        Ok(Arc::new(Self {
            root,
            home,
            cache,
            photos,
            render: Mutex::default(),
            live_render: Mutex::default(),
            layer_sources: Mutex::default(),
            progress: Mutex::default(),
            cleaned: Mutex::default(),
            cleaning: Mutex::default(),
            downloads: Mutex::new(()),
            db: Mutex::new(db),
            connection: RwLock::new(connection),
        }))
    }
    /// The network that cleans RAW photos. It needs no ONNX Runtime.
    pub(crate) fn raw_model(&self) -> PathBuf {
        self.root.join("models").join(RAW_MODEL)
    }
    pub fn status(&self) -> Result<V> {
        let (c, warning) = &*self.connection.read();
        let mut ai = lumen_ai::status();
        ai["raw"] = json!(self.raw_model().is_file());
        let n: i64 = self.db.lock().query_row(
            "SELECT COUNT(*) FROM photos WHERE scope='local'",
            [],
            |r| r.get(0),
        )?;
        Ok(
            json!({"connected":c.is_some(),"url":c.as_ref().map(|c|&*c.url).unwrap_or(""),"local":n,
            "ai":ai,"lens":self.root.join("native/lensfun/SOURCE.txt").is_file(),"warning":warning,"engine":"Rust","originalRecovery":true,"gradeGraph":1,"version":env!("CARGO_PKG_VERSION")}),
        )
    }
    pub fn connect(&self, data: &V) -> Result<V> {
        let c = ImmichClient::new(text(data, "url"), text(data, "key"))?;
        c.test()?;
        let file = self.home.join("connection.dat");
        if data["remember"] != false {
            save_config(&file, &c.url, text(data, "key"))?
        } else {
            clear_config(&file)?
        }
        *self.connection.write() = (Some(c), String::new());
        self.status()
    }
    pub fn disconnect(&self) -> Result<V> {
        clear_config(&self.home.join("connection.dat"))?;
        *self.connection.write() = (None, String::new());
        self.status()
    }
    pub fn cloud(&self) -> Result<ImmichClient> {
        self.connection
            .read()
            .0
            .clone()
            .ok_or_else(|| fail(409, "Immich サーバーに接続してください。"))
    }
    pub fn matching(&self, p: &V) -> Result<ImmichClient> {
        let c = self.cloud()?;
        if p["source"] != "cloud" || p["scope"] != c.scope {
            return Err(fail(409, "接続先が変更されました。"));
        }
        Ok(c)
    }
    pub fn list(&self, q: &QueryMap) -> Result<V> {
        let get = |k: &str| q.get(k).map(String::as_str).unwrap_or("");
        let flag = |k: &str| matches!(get(k), "1" | "true" | "True");
        let page = get("page").parse::<u32>().unwrap_or(1).clamp(1, 10_000_000);
        let query = get("query");
        let (favorite, raw) = (flag("favorite"), flag("raw"));
        let mut rows = Vec::new();
        let size = 80u32;
        if get("source") == "cloud" {
            let c = self.cloud()?;
            let narrow = Narrow {
                no_album: flag("noAlbum"),
                tag: get("tag").to_owned(),
            };
            let mut result = c.search(page, size, query, favorite, get("album"), raw, &narrow)?;
            let mut db = self.db.lock();
            let tr = db.transaction()?;
            for mut item in result["items"]
                .take()
                .as_array()
                .context("写真の一覧を取得できません。")?
                .iter()
                .cloned()
            {
                let remote = item["id"].take();
                let uid = format!(
                    "i{}",
                    hash(format!(
                        "{}-{}",
                        c.scope,
                        remote.as_str().unwrap_or_default()
                    ))
                );
                let checksum = hash(text(&item, "checksum"));
                let ext = extension(text(&item, "name"));
                item["id"] = json!(uid);
                item["remote"] = remote;
                item["scope"] = json!(c.scope);
                item["source"] = json!("cloud");
                item["file"] = json!(format!("{uid}-{}.{}", &checksum[..12], ext));
                tr.execute("INSERT INTO photos(id,scope,info) VALUES(?,?,?) ON CONFLICT(id) DO UPDATE SET info=excluded.info",params![uid,c.scope,item])?;
                let (edited, marks): (bool, V) = tr.query_row(
                    "SELECT edits!='{}',marks FROM photos WHERE id=?",
                    [&uid],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                rows.push(local_summary(&item, edited, marks));
            }
            tr.commit()?;
            result["items"] = V::Array(rows);
            return Ok(result);
        }
        let local = get("source") == "local";
        let order = if local { "rowid DESC" } else { "id" };
        let term = query.to_lowercase();
        let db = self.db.lock();
        let mut stmt = db.prepare(&format!(
            "SELECT info, edits!='{{}}',marks FROM photos WHERE scope=? ORDER BY {order}"
        ))?;
        let found = stmt.query_map([if local { "local" } else { "sample" }], |r| {
            Ok((r.get::<_, V>(0)?, r.get::<_, bool>(1)?, r.get::<_, V>(2)?))
        })?;
        let start = (page - 1) * size;
        let mut total = 0;
        for entry in found {
            let (info, edited, marks) = entry?;
            if (raw && info["raw"] != true) || (favorite && info["favorite"] != true) {
                continue;
            }
            if !term.is_empty()
                && ![
                    text(&info, "name"),
                    text(&marks, "tags"),
                    text(&marks, "title"),
                ]
                .iter()
                .any(|x| x.to_lowercase().contains(&term))
            {
                continue;
            }
            if total >= start && total < start + size {
                rows.push(local_summary(&info, edited, marks))
            }
            total += 1;
        }
        Ok(json!({"items":rows,"total":total,"next":(total>start+size).then_some(page+1)}))
    }
    pub fn photo(&self, uid: &str) -> Result<V> {
        let (scope, mut p, edits, marks, versions, rev): (String, V, V, V, V, String) = self
            .db
            .lock()
            .query_row(
                "SELECT scope,info,edits,marks,versions FROM photos WHERE id=?",
                [uid],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        revision(r)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| fail(404, "写真が見つかりません。"))?;
        if !matches!(scope.as_str(), "local" | "sample") && self.cloud()?.scope != scope {
            return Err(fail(404, "写真が見つかりません。"));
        }
        p["edits"] = upgrade_masks(edits);
        p["marks"] = marks;
        p["versions"] = versions;
        for v in p["versions"].as_array_mut().into_iter().flatten() {
            if v.get("edits").is_some() {
                v["edits"] = upgrade_masks(v["edits"].take());
            }
        }
        p["revision"] = json!(rev);
        if p["source"] == "cloud" && self.recovery_path(&p)?.is_file() {
            p["recovered"] = json!(true);
        }
        Ok(p)
    }
    pub fn original(&self, p: &V) -> Result<PathBuf> {
        let file = text(p, "file");
        ensure!(
            !file.is_empty()
                && file
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
                && !file.starts_with('.'),
            "ファイル情報が無効です。"
        );
        match text(p, "source") {
            "local" => Ok(self.photos.join(file)),
            "sample" => Ok(self.root.join("samples").join(file)),
            "cloud" => {
                let c = self.matching(p)?;
                let path = self.cache.join(file);
                // Downloads land under a temporary name and are renamed when
                // complete, so a file at either path is whole. Checking first
                // keeps live frames from waiting behind another photo's download.
                let recovered = self.recovery_path(p)?;
                if recovered.is_file() {
                    return Ok(recovered);
                }
                if path.is_file() {
                    return Ok(path);
                }
                let _guard = self.downloads.lock();
                let recovered = self.recovery_path(p)?;
                if recovered.is_file() {
                    return Ok(recovered);
                }
                if !path.is_file() {
                    c.download(
                        text(p, "remote"),
                        &path,
                        p["checksum"].as_str().filter(|s| !s.is_empty()),
                    )?;
                }
                Ok(path)
            }
            _ => Err(fail(422, "写真の保存場所が不明です。")),
        }
    }
    pub fn retain(&self, path: &Path, name: &str) -> Result<V> {
        let ext = extension(name);
        ensure!(valid_extension(&ext), "未対応の写真形式です。");
        let mut h = Sha256::new();
        let mut r = BufReader::with_capacity(1 << 19, fs::File::open(path)?);
        let mut buf = vec![0; 1 << 19];
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        drop(r);
        let uid = format!("l{:x}", h.finalize());
        let file = format!("{uid}.{ext}");
        let mut data = lumen_engine::metadata(path)?;
        ensure!(
            data["width"].as_u64().unwrap_or(0) > 0,
            "画像を開けません。"
        );
        data["source"] = json!("local");
        data["name"] = json!(name);
        data["file"] = json!(file);
        data["id"] = json!(uid);
        data["favorite"] = json!(false);
        let out = self.photos.join(&file);
        {
            let db = self.db.lock();
            if !out.exists() {
                fs::rename(path, &out)?
            }
            db.execute(
                "INSERT OR IGNORE INTO photos(id,scope,info) VALUES(?,'local',?)",
                params![uid, data],
            )?;
        }
        self.photo(&uid)
    }
    // Recheck while holding the same lock used for edit commits and thumbnail
    // invalidation. An earlier render may have finished after a batch edit.
    pub fn commit_preview(&self, uid: &str, edits: &V, tmp: tempfile::NamedTempFile) -> Result<()> {
        let db = self.db.lock();
        let current: V =
            db.query_row("SELECT edits FROM photos WHERE id=?", [uid], |r| r.get(0))?;
        if &current == edits {
            tmp.persist(self.cache.join(format!("{uid}.preview.jpg")))?;
        }
        Ok(())
    }
    pub fn save(&self, uid: &str, data: &V) -> Result<V> {
        self.photo(uid)?;
        let mut db = self.db.lock();
        let tr = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if let Some(expected) = data.get("ifRevision")
            && expected != &current_revision(&tr, uid)?
        {
            return Err(fail(
                409,
                "ほかの端末で写真の設定が変更されました。再読み込みしてから編集してください。",
            ));
        }
        if let Some(graph) = data.pointer("/edits/gradeGraph") {
            lumen_engine::validate_grade_graph(graph)?;
        }
        if let Some(points) = data.pointer("/edits/pointColors") {
            lumen_engine::validate_point_colors(points)?;
        }
        if let Some(upright) = data.pointer("/edits/upright").filter(|u| !u.is_null()) {
            lumen_engine::validate_upright(upright)?;
        }
        if let Some(layers) = data.pointer("/edits/layers") {
            lumen_engine::validate_layers(layers)?;
        }
        if let Some(saved) = data.pointer("/edits/selections") {
            lumen_engine::validate_saved(saved)?;
        }
        if let Some(comps) = data.pointer("/edits/comps") {
            lumen_engine::validate_comps(comps)?;
        }
        if let Some(notes) = data.pointer("/edits/notes") {
            lumen_engine::validate_notes(notes)?;
        }
        for k in ["cropQuad", "contentScale", "canvas"] {
            lumen_engine::validate_canvas(k, &data["edits"][k])?;
        }
        for k in ["edits", "versions", "marks"] {
            if let Some(v) = data.get(k) {
                ensure!(
                    (if k == "versions" {
                        v.is_array()
                    } else {
                        v.is_object()
                    }) && v.to_string().len() <= 8_000_000,
                    "保存データの形式またはサイズをご確認ください。"
                );
                tr.execute(
                    &format!("UPDATE photos SET {k}=?,updated=unixepoch('subsec') WHERE id=?"),
                    params![v, uid],
                )?;
            }
        }
        let revision = current_revision(&tr, uid)?;
        tr.commit()?;
        if data.get("edits").is_some() {
            let _ = fs::remove_file(self.cache.join(format!("{uid}.preview.jpg")));
        }
        Ok(json!({"saved":true,"revision":revision}))
    }
    pub fn favorite(&self, uid: &str, flag: bool) -> Result<V> {
        let p = self.photo(uid)?;
        if p["source"] == "cloud" {
            self.matching(&p)?.favorite(text(&p, "remote"), flag)?;
        }
        self.db.lock().execute(
            "UPDATE photos SET info=json_set(info,'$.favorite',json(?)) WHERE id=?",
            params![flag.to_string(), uid],
        )?;
        Ok(json!({"favorite":flag}))
    }
    pub fn sync(&self, p: &V, data: &V) -> Result<V> {
        let c = self.matching(p)?;
        let id = text(p, "remote");
        match text(data, "direction") {
            "push" => {
                let mut payload = json!({"savedAt":chrono::Local::now().to_rfc3339()});
                for k in ["edits", "marks", "versions", "checksum"] {
                    payload[k] = p[k].clone()
                }
                c.save_edits(id, &payload)?;
                Ok(json!({"saved":true}))
            }
            "pull" => {
                let result = c
                    .load_edits(id)?
                    .ok_or_else(|| fail(404, "この写真の Lumen 設定はまだありません。"))?;
                if result["checksum"] != p["checksum"] {
                    return Err(fail(409, "オリジナルと設定が一致しません。"));
                }
                Ok(result)
            }
            _ => Err(fail(422, "設定の同期方向を確認してください。")),
        }
    }
    pub fn presets(&self, data: Option<&V>) -> Result<V> {
        let db = self.db.lock();
        if let Some(d) = data {
            let n = text(d, "name").trim();
            ensure!(
                !n.is_empty() && n.chars().count() <= 80,
                "プリセット名を確認してください。"
            );
            if d["delete"] == true {
                db.execute("DELETE FROM presets WHERE name=?", [n])?;
            } else {
                ensure!(d["edits"].is_object(), "無効な形式です。");
                db.execute(
                    "INSERT OR REPLACE INTO presets VALUES(?,?)",
                    params![n, &d["edits"]],
                )?;
            }
        }
        let mut stmt = db.prepare("SELECT name, settings FROM presets ORDER BY name")?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({"name":r.get::<_,String>(0)?,"edits":r.get::<_,V>(1)?}))
        })?;
        Ok(V::Array(rows.collect::<rusqlite::Result<Vec<_>>>()?))
    }
}
