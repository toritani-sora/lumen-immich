//! Optional second listener for the native Android client. Never forward traffic
//! to the desktop HTTP port: expose only the explicitly allowed photo routes.
mod profile;
#[cfg(test)]
mod tests;
mod transport;

use crate::{
    Activity, fail, failure,
    library::{App, hash},
    now, run_on_worker, text,
};
use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{MethodRouter, get, post},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use parking_lot::Mutex;
use profile::Profile;
use qrcode::{QrCode, render::svg};
use serde_json::{Value as V, json};
use std::{
    net::{IpAddr, Ipv4Addr},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;

const TTL: Duration = Duration::from_secs(300);
const DEFAULT_PORT: u16 = 47640;
const NOT_ENABLED: &str = "PC で Android 接続を開始してください。";
const INVALID_PAIR: &str = "招待情報を確認できません。PC で新しい QR コードを作成してください。";
const AUTH_REQUIRED: &str = "Android の登録が無効です。PC で再度ペアリングしてください。";

fn secret<const N: usize>() -> Result<String> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|_| fail(500, "乱数を取得できません。"))?;
    let mut hex = String::with_capacity(N * 2);
    for b in bytes {
        use std::fmt::Write;
        write!(hex, "{b:02x}")?;
    }
    Ok(hex)
}
fn equal(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}
// Shared address space alone does not identify a Tailscale adapter. Exclude
// internal services, including Quad100, on both sides of a connection.
// https://tailscale.com/docs/reference/reserved-ip-addresses
fn tailnet_ip(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    matches!(octets, [100, 64..=127, _, _])
        && !matches!(
            octets,
            [100, 100, 0 | 100, _] | [100, 115, 92 | 93, _] | [100, 101, 102, 103]
        )
}
fn tailscale_adapter(name: &str, up: bool, ip: Ipv4Addr) -> bool {
    // if-addrs maps name to FriendlyName on Windows.
    up && name.eq_ignore_ascii_case("Tailscale") && tailnet_ip(ip)
}
#[cfg(target_os = "macos")]
fn mac_tailnet_v4() -> Option<Ipv4Addr> {
    use std::process::{Command, Stdio};
    // macOS assigns a generic utunN interface name to VPNs. Ask the local
    // Tailscale CLI which IPv4 address actually belongs to this device.
    let executable = [
        "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
        "/opt/homebrew/bin/tailscale",
        "/usr/local/bin/tailscale",
    ]
    .into_iter()
    .find(|path| std::path::Path::new(path).is_file())?;
    let mut child = Command::new(executable)
        .env("TAILSCALE_BE_CLI", "1")
        .args(["ip", "-4"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return None,
            Ok(None) if start.elapsed() < Duration::from_secs(2) => {
                std::thread::sleep(Duration::from_millis(25));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let output = child.wait_with_output().ok()?;
    std::str::from_utf8(&output.stdout)
        .ok()?
        .trim()
        .parse()
        .ok()
}
#[cfg(target_os = "macos")]
fn mac_tunnel(name: &str, up: bool, ip: Ipv4Addr, verified: Option<Ipv4Addr>) -> bool {
    up && tailnet_ip(ip)
        && Some(ip) == verified
        && (tailscale_adapter(name, up, ip)
            || ["utun", "tun", "tailscale"].iter().any(|prefix| {
                name.strip_prefix(*prefix).is_some_and(|index| {
                    !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit())
                })
            }))
}
fn hosts() -> (Vec<Ipv4Addr>, Vec<Ipv4Addr>) {
    let mut options = Vec::new();
    let mut tailscale = Vec::new();
    #[cfg(target_os = "macos")]
    let verified = std::cell::OnceCell::new();
    for interface in if_addrs::get_if_addrs().unwrap_or_default() {
        let IpAddr::V4(ip) = interface.ip() else {
            continue;
        };
        if ip.is_private() {
            options.push(ip);
            continue;
        }
        #[cfg(target_os = "macos")]
        let valid = tailnet_ip(ip)
            && mac_tunnel(
                &interface.name,
                interface.is_oper_up(),
                ip,
                *verified.get_or_init(mac_tailnet_v4),
            );
        #[cfg(not(target_os = "macos"))]
        let valid = tailscale_adapter(&interface.name, interface.is_oper_up(), ip);
        if valid {
            tailscale.push(ip);
        }
    }
    options.sort_by_key(|v| (v.octets()[0] != 192, *v));
    options.dedup();
    tailscale.sort_unstable();
    tailscale.dedup();
    options.extend_from_slice(&tailscale);
    options.push(Ipv4Addr::LOCALHOST);
    (options, tailscale)
}
fn allowed_peer(host: Ipv4Addr, remote: IpAddr) -> bool {
    let IpAddr::V4(peer) = remote else {
        return false;
    };
    if host.is_loopback() {
        peer.is_loopback()
    } else if host.is_private() {
        peer.is_private() || peer.is_loopback()
    } else {
        tailnet_ip(host) && tailnet_ip(peer)
    }
}

struct Invitation {
    code: String,
    started: Instant,
    details: V,
}
impl Invitation {
    fn new(host: Ipv4Addr, port: u16, pin: &str) -> Result<Self> {
        let code = secret::<16>()?;
        let url = format!("lumen://pair#v1~{host}~{port}~{pin}~{code}");
        let svg = QrCode::new(&url)?
            .render::<svg::Color>()
            .min_dimensions(460, 460)
            .build();
        let qr = format!("data:image/svg+xml;base64,{}", STANDARD.encode(svg));
        Ok(Self {
            code,
            started: Instant::now(),
            details: json!({"url":url,"qr":qr,"expiresAt":now()+TTL.as_secs()}),
        })
    }
    fn valid(&self) -> bool {
        self.started.elapsed() < TTL
    }
}
struct Active {
    generation: u64,
    task: JoinHandle<()>,
    invite: Option<Invitation>,
}
#[derive(Default)]
struct Configuration {
    running: Option<Active>,
    profile: Option<Profile>,
    generation: u64,
}

pub(crate) struct Hub {
    config: Mutex<Configuration>,
    path: PathBuf,
    app: App,
}

#[derive(Clone)]
struct Session {
    hub: Arc<Hub>,
    generation: u64,
    host: Ipv4Addr,
}
impl Session {
    fn pair(&self, body: &V) -> Result<V> {
        let mut state = self.hub.config.lock();
        let valid = state
            .running
            .as_ref()
            .filter(|a| a.generation == self.generation)
            .and_then(|a| a.invite.as_ref())
            .is_some_and(|invite| invite.valid() && equal(&invite.code, text(body, "code")));
        if !valid {
            return Err(fail(401, INVALID_PAIR));
        }
        let token = state
            .profile
            .as_mut()
            .context(NOT_ENABLED)?
            .add(&self.hub.path, text(body, "name"))?;
        if let Some(active) = state.running.as_mut() {
            active.invite = None
        }
        Ok(json!({"token":token}))
    }
    fn auth(&self, token: &str) -> Option<String> {
        let config = self.hub.config.lock();
        if config.running.as_ref()?.generation != self.generation {
            return None;
        }
        config.profile.as_ref()?.authenticate(token)
    }
}

impl Hub {
    fn control(self: &Arc<Self>, body: &V) -> Result<V> {
        let mut config = self.config.lock();
        if config
            .running
            .as_ref()
            .is_some_and(|r| r.task.is_finished())
        {
            config.running = None;
        }
        let (options, tailscale) = hosts();
        // If the tunnel disappears, close all associated sockets and invalidate
        // the invitation. Never silently move a running listener onto the LAN.
        if let Some(profile) = config.profile.as_ref()
            && tailnet_ip(profile.host)
            && !tailscale.contains(&profile.host)
            && let Some(active) = config.running.take()
        {
            active.task.abort();
        }
        if config.profile.is_none() {
            config.profile = Profile::load(&self.path).map_err(|_| {
                fail(
                    500,
                    "このユーザーアカウントで mobile.dat を読み込めません。",
                )
            })?;
        }
        let mut host = config
            .profile
            .as_ref()
            .map(|p| p.host)
            .filter(|h| config.running.is_some() || options.contains(h))
            .unwrap_or(options[0]);
        let mut port = config
            .profile
            .as_ref()
            .map(|p| p.port)
            .unwrap_or(DEFAULT_PORT);
        match text(body, "action") {
            "start" => {
                ensure!(config.running.is_none(), "Android 接続は既に有効です。");
                if let Some(h) = body.get("host") {
                    host = h
                        .as_str()
                        .and_then(|s| s.parse().ok())
                        .filter(|ip| options.contains(ip))
                        .context(
                            "この PC の LAN または Tailscale の IPv4 アドレスを選んでください。",
                        )?;
                }
                if let Some(p) = body.get("port") {
                    port = p
                        .as_u64()
                        .and_then(|n| u16::try_from(n).ok())
                        .filter(|n| *n >= 1024)
                        .context("ポートは 1024 ～ 65535 で指定してください。")?;
                }
                let tcp = std::net::TcpListener::bind((host, port)).map_err(|_| {
                    fail(
                        409,
                        "このアドレスとポートでは待ち受けできません。使用状況を確認してください。",
                    )
                })?;
                tcp.set_nonblocking(true)?;
                let tcp = tokio::net::TcpListener::from_std(tcp)?;
                if config.profile.is_none() {
                    config.profile = Some(Profile::generate(host, port)?)
                }
                let profile = config.profile.as_mut().context(NOT_ENABLED)?;
                let acceptor = profile.tls()?;
                let invite = Invitation::new(host, port, &profile.pin())?;
                profile.host = host;
                profile.port = port;
                profile
                    .save(&self.path)
                    .map_err(|_| fail(500, "Android 接続の設定を保存できません。"))?;
                config.generation += 1;
                let generation = config.generation;
                let session = Session {
                    hub: self.clone(),
                    generation,
                    host,
                };
                let task = tokio::spawn(transport::serve(tcp, acceptor, session));
                config.running = Some(Active {
                    generation,
                    task,
                    invite: Some(invite),
                });
            }
            "invite" => {
                let pin = config.profile.as_ref().context(NOT_ENABLED)?.pin();
                let active = config.running.as_mut().context(NOT_ENABLED)?;
                active.invite = Some(Invitation::new(host, port, &pin)?);
            }
            "revoke" => {
                config
                    .profile
                    .as_mut()
                    .context("端末が登録されていません。")?
                    .revoke(&self.path, text(body, "id"))?;
            }
            "stop" => {
                if let Some(active) = config.running.take() {
                    active.task.abort()
                }
            }
            "status" => {}
            _ => return Err(fail(400, "Android 接続の操作を確認してください。")),
        }
        let invite = config
            .running
            .as_mut()
            .and_then(|r| {
                if r.invite.as_ref().is_some_and(|i| !i.valid()) {
                    r.invite = None
                }
                r.invite.as_ref().map(|i| &i.details)
            })
            .cloned();
        let profile = config.profile.as_ref();
        let devices: Vec<_> = profile
            .into_iter()
            .flat_map(|p| &p.devices)
            .map(|d| json!({"id":d.id,"name":d.name,"createdAt":d.created_at}))
            .collect();
        Ok(json!({
            "enabled":config.running.is_some(),"hosts":options,"tailscaleHosts":tailscale,"host":host,"port":port,
            "fingerprint":profile.map(Profile::pin).unwrap_or_default(),"devices":devices,"invite":invite,
        }))
    }
}

/// The desktop's pairing state, shared by /api/mobile and the native app.
pub(crate) fn hub(app: App) -> Arc<Hub> {
    Arc::new(Hub {
        path: app.home.join("mobile.dat"),
        config: Mutex::default(),
        app,
    })
}

/// Pairing controls for the native app, which runs outside the server's
/// runtime: the listener it starts belongs to that runtime.
#[derive(Clone)]
#[cfg_attr(target_os = "android", allow(dead_code))]
pub(crate) struct Pairing {
    pub hub: Arc<Hub>,
    pub runtime: tokio::runtime::Handle,
}

#[cfg_attr(target_os = "android", allow(dead_code))]
impl Pairing {
    pub fn control(&self, body: &V) -> Result<V> {
        let _guard = self.runtime.enter();
        self.hub.control(body)
    }
}

// Never expose this route from the mobile listener.
pub fn desktop(hub: Arc<Hub>) -> MethodRouter<App> {
    post(move |Json(body): Json<V>| async move {
        run_on_worker(move || Ok(Json(hub.control(&body)?).into_response())).await
    })
    .layer(DefaultBodyLimit::max(1024))
}

fn allowed(method: &Method, path: &str) -> bool {
    let Some(route) = path.strip_prefix("/api/") else {
        return false;
    };
    let (operation, key) = route.split_once('/').unwrap_or((route, ""));
    if !key.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    if method == Method::GET {
        matches!(
            route,
            "status" | "ping" | "albums" | "tags" | "photos" | "presets" | "cache" | "fonts"
        ) || !key.is_empty() && matches!(operation, "thumb" | "photo" | "inspect" | "effect")
    } else if method == Method::POST {
        matches!(
            route,
            "pair"
                | "unpair"
                | "presets"
                | "paste"
                | "paste/undo"
                | "merge"
                | "export"
                | "import"
                | "boxes"
        ) || !key.is_empty()
            && matches!(
                operation,
                "render"
                    | "stop"
                    | "save"
                    | "auto"
                    | "upright"
                    | "align"
                    | "favorite"
                    | "sync"
                    | "recover"
            )
    } else {
        false
    }
}

async fn check(State(session): State<Session>, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let headers = req.headers();
    if headers.contains_key(header::ORIGIN) || !allowed(req.method(), path) {
        return failure(fail(403, "この操作は PC からのみ利用できます。"));
    }
    if path != "/api/pair" {
        let token = headers
            .get(header::AUTHORIZATION)
            .and_then(|h| h.to_str().ok())
            .and_then(|h| h.strip_prefix("Bearer "));
        let id = token.and_then(|t| session.auth(t));
        let Some(id) = id.filter(|_| headers.get("x-lumen").is_some_and(|h| h == "1")) else {
            return failure(fail(401, AUTH_REQUIRED));
        };
        if path == "/api/unpair" {
            return run_on_worker(move || {
                session.hub.control(&json!({"action":"revoke","id":id}))?;
                Ok(Json(json!({"revoked":true})).into_response())
            })
            .await;
        }
    }
    let _active = Activity::new();
    let mut res = if path == "/api/pair" {
        match tokio::time::timeout(Duration::from_secs(10), next.run(req)).await {
            Ok(r) => r,
            Err(_) => return StatusCode::REQUEST_TIMEOUT.into_response(),
        }
    } else {
        next.run(req).await
    };
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    res
}

async fn pair(State(session): State<Session>, Json(body): Json<V>) -> Response {
    run_on_worker(move || Ok(Json(session.pair(&body)?).into_response())).await
}
async fn status(State(session): State<Session>) -> Response {
    run_on_worker(move || {
        let mut info = session.hub.app.status()?;
        info["url"] = json!("");
        info["mobile"] = json!(true);
        info["mobileNetwork"] = json!(if tailnet_ip(session.host) {
            "tailscale"
        } else {
            "lan"
        });
        Ok(Json(info).into_response())
    })
    .await
}
fn router(session: Session) -> Router {
    let api = Router::new()
        .route("/api/{*path}", get(crate::read).post(crate::write))
        .layer(DefaultBodyLimit::max(24 * 1024 * 1024))
        .route(
            "/api/import",
            post(crate::upload).layer(DefaultBodyLimit::max(512 * 1024 * 1024 + 65536)),
        )
        .route(
            "/api/recover/{id}",
            post(crate::recover).layer(DefaultBodyLimit::max(512 * 1024 * 1024 + 65536)),
        )
        .with_state(session.hub.app.clone());
    api.merge(
        Router::new()
            .route("/api/status", get(status))
            .route("/api/pair", post(pair).layer(DefaultBodyLimit::max(2048)))
            .with_state(session.clone()),
    )
    .layer(middleware::from_fn_with_state(session, check))
}
