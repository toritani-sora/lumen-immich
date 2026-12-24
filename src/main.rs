#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(not(target_os = "android"))]
mod gui;
mod library;
mod mobile;
mod photo;
use crate::library::{App, QueryMap, Studio};
use crate::photo::{Download, Export};
use anyhow::{Context, Result, bail, ensure};
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Multipart, Path as Route, Query, Request, State},
    http::{Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value as V, json};
use std::{
    env, fs,
    io::{Read, Write},
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::io::AsyncWriteExt;

fn text<'a>(v: &'a V, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
fn fail(status_code: u16, message: &str) -> anyhow::Error {
    lumen_immich::ImmichError {
        status_code,
        message: message.into(),
    }
    .into()
}
fn failure(err: anyhow::Error) -> Response {
    let (status, detail) = if let Some(e) = err.downcast_ref::<lumen_immich::ImmichError>() {
        (e.status_code, e.message.clone())
    } else if err.is::<std::io::Error>() {
        (
            500,
            "ファイルを開けません。空き容量とアクセス権を確認してください。".to_owned(),
        )
    } else {
        (422, err.to_string())
    };
    (
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        Json(json!({"detail":detail})),
    )
        .into_response()
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
static LAST: AtomicU64 = AtomicU64::new(0);
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
struct Activity;
impl Activity {
    fn new() -> Self {
        ACTIVE.fetch_add(1, Ordering::Relaxed);
        Self
    }
}
impl Drop for Activity {
    fn drop(&mut self) {
        LAST.store(now(), Ordering::Relaxed);
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

/// The Android app starts this server inside the app and proxies every request
/// with a per-launch secret, so other apps on the phone cannot use it.
fn local_token() -> Option<&'static [u8]> {
    static TOKEN: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
    TOKEN
        .get_or_init(|| {
            env::var("LUMEN_LOCAL_TOKEN")
                .ok()
                .filter(|t| t.len() >= 32)
                .map(String::into_bytes)
        })
        .as_deref()
}
async fn guard(req: Request, next: Next) -> Response {
    let h = req.headers();
    let val = |key: &str| h.get(key).and_then(|v| v.to_str().ok()).unwrap_or_default();
    if let Some(token) = local_token() {
        use subtle::ConstantTimeEq;
        let given = val("x-lumen-token").as_bytes();
        if given.len() != token.len() || !bool::from(given.ct_eq(token)) {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    let host = val("host");
    let (addr, port) = host.split_once(':').unwrap_or((host, "80"));
    let origin = format!("http://{host}");
    if !matches!(addr, "127.0.0.1" | "localhost")
        || port.parse::<u16>().is_err()
        || !matches!(val("sec-fetch-site"), "" | "none" | "same-origin")
        || (h.contains_key("origin") && val("origin") != origin)
        || (!matches!(*req.method(), Method::GET | Method::HEAD) && val("x-lumen") != "1")
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let _active = Activity::new();
    let mut res = next.run(req).await;
    let headers = res.headers_mut();
    for (key, value) in [
        ("cache-control", "no-store"),
        ("referrer-policy", "no-referrer"),
        ("x-content-type-options", "nosniff"),
        ("cross-origin-resource-policy", "same-origin"),
        (
            "content-security-policy",
            "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'; object-src 'none'",
        ),
    ] {
        headers.insert(key, axum::http::HeaderValue::from_static(value));
    }
    res
}
fn bytes(data: Vec<u8>, mime: &str) -> Response {
    ([(header::CONTENT_TYPE, mime)], data).into_response()
}
async fn asset(State(app): State<App>, Route(name): Route<String>) -> Response {
    if !name
        .bytes()
        .all(|v| v.is_ascii_alphanumeric() || b"_-.".contains(&v))
        || name.starts_with('.')
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mime = match library::extension(&name).as_str() {
        "html" => "text/html; charset=utf-8",
        "svg" => "image/svg+xml",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "ttf" => "font/ttf",
        "txt" => "text/plain; charset=utf-8",
        "wasm" => "application/wasm",
        "json" => "application/json",
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    match tokio::fs::read(app.root.join("static").join(name)).await {
        Ok(v) => bytes(v, mime),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}
async fn index(s: State<App>) -> Response {
    asset(s, Route("index.html".into())).await
}
async fn run_on_worker<F>(f: F) -> Response
where
    F: FnOnce() -> Result<Response> + Send + 'static,
{
    match tokio::task::spawn_blocking(move || {
        let _active = Activity::new();
        f()
    })
    .await
    {
        Ok(result) => result.unwrap_or_else(failure),
        Err(_) => failure(fail(500, "処理を完了できませんでした。")),
    }
}
fn file_response(d: Download) -> Result<Response> {
    let size = d.file.metadata()?.len();
    let file = tokio::fs::File::from_std(fs::File::open(&d.file)?);
    let stream = tokio_util::io::ReaderStream::new(tokio::io::BufReader::new(KeepFile {
        file,
        _temp: d.folder,
    }));
    let kind = match library::extension(&d.name).as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "tif" | "tiff" => "image/tiff",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    };
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, kind)
        .header(header::CONTENT_LENGTH, size)
        .header(header::CONTENT_DISPOSITION, "attachment")
        .body(Body::from_stream(stream))?)
}
struct KeepFile {
    file: tokio::fs::File,
    _temp: tempfile::TempDir,
}
impl tokio::io::AsyncRead for KeepFile {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().file).poll_read(cx, buf)
    }
}
async fn read(
    State(s): State<App>,
    Route(path): Route<String>,
    Query(q): Query<QueryMap>,
) -> Response {
    run_on_worker(move || {
        let (endpoint, id) = path.split_once('/').unwrap_or((&path, ""));
        let v = match endpoint {
            "ping" => json!({"progress":*s.progress.lock()}),
            "status" => s.status()?,
            "albums" => s.cloud()?.albums()?,
            "tags" => s.cloud()?.tags()?,
            "photos" => s.list(&q)?,
            "photo" if q.get("alternatives").is_some_and(|v| v == "true") => {
                s.alternatives(&s.photo(id)?)?
            }
            "photo" => s.photo(id)?,
            "inspect" => {
                let p = s.photo(id)?;
                let mut data = lumen_engine::metadata(&s.original(&p)?)?;
                if let Some(extra) = p["exif"].as_object() {
                    for (k, v) in extra {
                        if data["exif"][k].is_null() {
                            data["exif"][k] = v.clone()
                        }
                    }
                }
                if !text(&p, "date").is_empty() {
                    data["date"] = p["date"].clone()
                }
                data
            }
            "presets" => s.presets(None)?,
            "workspaces" => s.workspaces(None)?,
            "palettes" => s.palettes(None)?,
            "cache" => s.cached_bytes(false)?,
            "fonts" => V::Array(lumen_engine::fonts()),
            "thumb" => {
                let p = s.photo(id)?;
                let (v, m) = s.thumbnail(&p, q.get("preview").is_some_and(|x| x == "true"))?;
                return Ok(bytes(v, &m));
            }
            "effect" => {
                let kind = q.get("type").map(String::as_str).unwrap_or("");
                return Ok(bytes(s.effect_sample(&s.photo(id)?, kind)?, "image/jpeg"));
            }
            _ => return Err(fail(404, "該当する操作がありません。")),
        };
        Ok(Json(v).into_response())
    })
    .await
}
async fn write(State(s): State<App>, Route(path): Route<String>, Json(body): Json<V>) -> Response {
    run_on_worker(move || {
        let (endpoint, id) = path.split_once('/').unwrap_or((&path, ""));
        let v = match endpoint {
            "connect" => s.connect(&body)?,
            "disconnect" => s.disconnect()?,
            "presets" => s.presets(Some(&body))?,
            "workspaces" => s.workspaces(Some(&body))?,
            "palettes" => s.palettes(Some(&body))?,
            "favorite" => s.favorite(id, body["value"] == true)?,
            "sync" => s.sync(&s.photo(id)?, &body)?,
            "cache" if id == "clear" => s.cached_bytes(true)?,
            "save" => s.save(id, &body)?,
            "paste" if id.is_empty() => s.paste(&body, false)?,
            "paste" if id == "undo" => s.paste(&body, true)?,
            "auto" => lumen_engine::auto(&s.original(&s.photo(id)?)?)?,
            "upright" => {
                let mode = body["mode"].as_str().unwrap_or("");
                s.upright(&s.photo(id)?, &body["edits"], mode)?
            }
            "align" => s.align(&s.photo(id)?, &body["edits"], text(&body, "asset"))?,
            // The boxes of text, shape and image layers on a canvas of this size.
            "boxes" => {
                let side = |k: &str| body[k].as_u64().unwrap_or(1600).clamp(1, 20000) as usize;
                let (w, h) = (side("w"), side("h"));
                let all = body["layers"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                all.iter()
                    .take(lumen_engine::MAX_LAYERS)
                    .map(|l| json!(s.layer_box(l, w, h)))
                    .collect()
            }
            "merge" => s.merge(&body)?,
            "export" => match s.export(&body)? {
                Export::Cloud(v) => v,
                Export::Local(file) => return file_response(file),
            },
            "stop" => {
                s.stop_cleaning(|uid| uid == id);
                json!({})
            }
            "render" => {
                let (data, mime) = s.preview(id, &body)?;
                let mut res = bytes(data, mime);
                if let Ok(device) = text(&lumen_ai::status(), "device").parse() {
                    res.headers_mut().insert("x-lumen-device", device);
                }
                return Ok(res);
            }
            _ => return Err(fail(404, "該当する操作がありません。")),
        };
        Ok(Json(v).into_response())
    })
    .await
}
async fn upload(State(s): State<App>, mp: Multipart) -> Response {
    receive_photo(s, None, mp).await
}
async fn recover(State(s): State<App>, Route(id): Route<String>, mp: Multipart) -> Response {
    receive_photo(s, Some(id), mp).await
}
async fn receive_photo(s: App, recover_id: Option<String>, mut mp: Multipart) -> Response {
    let res: Result<_> = async {
        let mut field = mp.next_field().await?.context("写真がありません。")?;
        let name = photo::filename(
            field
                .file_name()
                .unwrap_or("image")
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(""),
        );
        let ext = library::extension(&name);
        ensure!(
            recover_id.is_some() || library::valid_extension(&ext),
            "未対応の写真形式です。"
        );
        let dir = tempfile::TempDir::new_in(&s.home)?;
        let path = dir.path().join(format!("input.{ext}"));
        let mut file =
            tokio::io::BufWriter::with_capacity(512 * 1024, tokio::fs::File::create(&path).await?);
        let mut count = 0usize;
        while let Some(b) = field.chunk().await? {
            count += b.len();
            ensure!(
                count <= 2 * 1024 * 1024 * 1024,
                "1 枚 2 GB まで読み込めます。"
            );
            file.write_all(&b).await?;
        }
        ensure!(count > 0, "写真のデータが空です。");
        file.flush().await?;
        drop(file);
        Ok(run_on_worker(move || {
            let _temp = dir;
            let result = match recover_id {
                Some(id) => s.recover_original(&id, &path)?,
                None => s.retain(&path, &name)?,
            };
            Ok(Json(result).into_response())
        })
        .await)
    }
    .await;
    res.unwrap_or_else(failure)
}
fn routes(s: App, hub: std::sync::Arc<mobile::Hub>) -> Router {
    let router = Router::new()
        .route("/", get(index))
        .route("/static/{name}", get(asset))
        .route("/api/mobile", mobile::desktop(hub))
        .route("/api/{*path}", get(read).post(write))
        .layer(DefaultBodyLimit::max(24 * 1024 * 1024));
    router
        .route(
            "/api/import",
            post(upload).layer(DefaultBodyLimit::max(2 * 1024 * 1024 * 1024 + 65536)),
        )
        .route(
            "/api/recover/{id}",
            post(recover).layer(DefaultBodyLimit::max(2 * 1024 * 1024 * 1024 + 65536)),
        )
        .layer(middleware::from_fn(guard))
        .with_state(s)
}
#[cfg(not(target_os = "macos"))]
fn open_app(url: &str) -> Result<()> {
    for (dir, exe) in [
        ("ProgramFiles(x86)", "Microsoft/Edge/Application/msedge.exe"),
        ("ProgramFiles", "Microsoft/Edge/Application/msedge.exe"),
        ("ProgramFiles", "Google/Chrome/Application/chrome.exe"),
        ("LOCALAPPDATA", "Google/Chrome/Application/chrome.exe"),
    ] {
        if let Some(base) = env::var_os(dir) {
            let path = PathBuf::from(base).join(exe);
            if path.is_file()
                && Command::new(path)
                    .arg(format!("--app={url}"))
                    .arg("--start-maximized")
                    .spawn()
                    .is_ok()
            {
                return Ok(());
            }
        }
    }
    Command::new("explorer.exe").arg(url).spawn()?;
    Ok(())
}
#[cfg(target_os = "macos")]
fn open_app(url: &str) -> Result<()> {
    // Launch Services opens the user's browser. No shell or browser-specific flags.
    ensure!(
        Command::new("/usr/bin/open").arg(url).status()?.success(),
        "ブラウザを開けません。"
    );
    Ok(())
}
fn runtime_root_at(exe: &std::path::Path) -> Result<PathBuf> {
    let has_resources = |p: &std::path::Path| {
        p.join("static/index.html").is_file() && lumen_engine::lensfun_path(p).is_dir()
    };
    #[cfg(target_os = "macos")]
    if let Some(contents) = exe.parent().and_then(std::path::Path::parent)
        && contents.ends_with("Contents")
    {
        // A damaged .app must not load a renderer from outside its bundle.
        let resources = contents.join("Resources");
        ensure!(
            has_resources(&resources),
            "Lumen.app のリソースが不足しています。アプリを再インストールしてください。"
        );
        return Ok(resources);
    }
    for p in exe.ancestors().skip(1).take(3) {
        if has_resources(p) {
            return Ok(p.to_owned());
        }
    }
    bail!("Lumen と同じ場所に native、models、static、samples フォルダーが必要です。")
}
fn data_home() -> Result<PathBuf> {
    if let Some(home) = env::var_os("LUMEN_HOME") {
        return Ok(PathBuf::from(home));
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::DirBuilderExt;
        let home = env::home_dir()
            .filter(|dir| dir.is_absolute())
            .context("ホームフォルダーを確認できません。")?
            .join("Library/Application Support/LumenStudio");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&home)?;
        Ok(home)
    }
    #[cfg(not(target_os = "macos"))]
    Ok(PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_default()).join("LumenStudio"))
}
#[cfg(all(test, target_os = "macos"))]
#[test]
fn bundle_uses_only_its_own_resources() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let bundle = dir.path().join("テスト Lumen.app/Contents");
    let exe = bundle.join("MacOS/Lumen");
    let assets = bundle.join("Resources");
    for base in [&bundle, &assets] {
        fs::create_dir_all(base.join("static"))?;
        fs::create_dir_all(lumen_engine::lensfun_path(base))?;
        fs::write(base.join("static/index.html"), "")?;
    }
    assert_eq!(runtime_root_at(&exe)?, assets);
    fs::remove_file(assets.join("static/index.html"))?;
    assert!(runtime_root_at(&exe).is_err());
    Ok(())
}
fn existing(addr: &str) -> bool {
    use std::net::TcpStream;
    let Ok(mut s) = TcpStream::connect(addr) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = write!(
        s,
        "GET /api/status HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    );
    let mut bytes = String::new();
    s.take(4096).read_to_string(&mut bytes).is_ok() && bytes.contains("\"engine\":\"Rust\"")
}
fn launch() -> Result<()> {
    // Android keeps executables and assets in separate app folders.
    let root = match env::var_os("LUMEN_ROOT") {
        Some(dir) => {
            let dir = PathBuf::from(dir);
            ensure!(
                dir.join("static/index.html").is_file()
                    && lumen_engine::lensfun_path(&dir).is_dir(),
                "LUMEN_ROOT に現像エンジンが見つかりません。"
            );
            dir
        }
        None => runtime_root_at(&env::current_exe()?)?,
    };
    let smoke = env::args().any(|a| a == "--desktop-check");
    let test_home = smoke.then(tempfile::tempdir).transpose()?;
    let home = match &test_home {
        Some(temp) => temp.path().to_owned(),
        None => data_home()?,
    };
    let headless = env::args().any(|a| a == "--server");
    let verify = env::args().any(|a| a == "--check");
    // Windows and macOS open the native editor. Linux does with --native.
    let desktop = (cfg!(any(windows, target_os = "macos")) || env::args().any(|a| a == "--native"))
        && !headless
        && !env::args().any(|a| a == "--browser");
    let port = if smoke {
        0
    } else {
        env::var("LUMEN_PORT")
            .unwrap_or_default()
            .parse::<u16>()
            .unwrap_or(47639)
    };
    let addr = format!("127.0.0.1:{port}");
    let address = |addr: &str| {
        format!(
            "http://{addr}/{}",
            if env::args().any(|a| a == "--android") {
                "#android"
            } else {
                ""
            }
        )
    };
    let listener = if verify {
        None
    } else {
        match std::net::TcpListener::bind(&addr) {
            Ok(l) => Some(l),
            Err(_) if !headless && !desktop && existing(&addr) => return open_app(&address(&addr)),
            // An older browser edition may still be running on the default port.
            Err(_) if desktop && existing(&addr) => {
                Some(std::net::TcpListener::bind("127.0.0.1:0")?)
            }
            Err(_) => bail!("ポート {port} は使用中です。環境変数 LUMEN_PORT で変更できます。"),
        }
    };
    lumen_engine::setup(&root);
    lumen_ai::setup(&root);
    let s = Studio::init(root, home.clone())?;
    if verify {
        ensure!(
            s.status()?["ai"]["available"] == true,
            "AI モデルを初期化できません。"
        );
        let (image, _) = s.preview("s00", &json!({"edge":320}))?;
        ensure!(image.len() > 100, "プレビューを作成できません。");
        return Ok(());
    }
    let listener = listener.context("サーバーを開始できません。")?;
    let url = address(&listener.local_addr()?.to_string());
    listener.set_nonblocking(true)?;
    LAST.store(now(), Ordering::Relaxed);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .max_blocking_threads(16)
        .build()?;
    #[cfg(not(target_os = "android"))]
    if desktop {
        let tcp = {
            let _guard = runtime.enter();
            tokio::net::TcpListener::from_std(listener)?
        };
        let (shutdown, done) = tokio::sync::oneshot::channel::<()>();
        let studio = s.clone();
        let hub = mobile::hub(s.clone());
        let pairing = mobile::Pairing {
            hub: hub.clone(),
            runtime: runtime.handle().clone(),
        };
        let task = runtime.spawn(async move {
            axum::serve(tcp, routes(s, hub))
                .with_graceful_shutdown(async {
                    let _ = done.await;
                })
                .await
        });
        let result = gui::run(studio, &url, smoke, pairing);
        let _ = shutdown.send(());
        runtime
            .block_on(async { tokio::time::timeout(Duration::from_secs(5), task).await })
            .ok();
        runtime.shutdown_timeout(Duration::from_secs(3));
        return result;
    }
    runtime.block_on(async move {
        let tcp = tokio::net::TcpListener::from_std(listener)?;
        let router = routes(s.clone(), mobile::hub(s));
        if !headless {
            open_app(&url)?
        }
        axum::serve(tcp, router)
            .with_graceful_shutdown(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(10)).await;
                    if !headless
                        && ACTIVE.load(Ordering::Relaxed) == 0
                        && now().saturating_sub(LAST.load(Ordering::Relaxed)) > 180
                    {
                        break;
                    }
                }
            })
            .await?;
        Ok(())
    })
}
fn main() {
    if let Err(e) = launch() {
        if !env::args().any(|a| a == "--server" || a == "--check" || a == "--desktop-check") {
            #[cfg(target_os = "macos")]
            {
                let _ = Command::new("/usr/bin/osascript")
                    .args([
                        "-e",
                        "on run argv",
                        "-e",
                        r#"display alert "Lumen を起動できませんでした" message (item 1 of argv) as critical"#,
                        "-e",
                        "end run",
                    ])
                    .arg(e.to_string())
                    .status();
            }
            #[cfg(windows)]
            {
                use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
                let message: Vec<_> = format!("起動できませんでした。\n{e}\0")
                    .encode_utf16()
                    .collect();
                let title: Vec<_> = "Lumen\0".encode_utf16().collect();
                // SAFETY: Both UTF-16 buffers are NUL-terminated and stay alive for the synchronous dialog.
                unsafe {
                    MessageBoxW(
                        std::ptr::null_mut(),
                        message.as_ptr(),
                        title.as_ptr(),
                        MB_ICONERROR,
                    );
                }
            }
        }
        eprintln!("{e:#}");
        std::process::exit(1)
    }
}
