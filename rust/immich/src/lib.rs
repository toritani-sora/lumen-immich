//! Blocking Immich client for the desktop application.
//! Run network methods on a blocking worker when using an async application.
//! Only authenticated calls to the configured host are allowed. No redirects,
//! inherited proxies, server response bodies in errors, or key-bearing URLs.

mod assets;
#[cfg(feature = "backup")]
pub mod backup;
mod config;
mod search;
pub use assets::verify_original;

pub use config::{clear_config, decrypt_local, encrypt_local, load_config, save_config};
pub use search::{is_raw, Narrow, RAW_EXTS};

use anyhow::Result;
use reqwest::{
    blocking::{Client, RequestBuilder, Response},
    header::HeaderValue,
    redirect::Policy,
    Method,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    fmt,
    io::Read,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

const MIB: u64 = 1024 * 1024;
const INVALID: &str =
    "Immich の応答を確認できません。サーバーの URL とバージョンをご確認ください。";
const TOO_LARGE: &str = "Immich のデータがサイズ上限を超えています。";
const INTERRUPTED: &str = "Immich からのデータ転送が途中で終了しました。";

#[derive(Debug)]
pub struct ImmichError {
    pub status_code: u16,
    pub message: String,
}

impl fmt::Display for ImmichError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for ImmichError {}

fn error(status_code: u16, message: impl Into<String>) -> anyhow::Error {
    ImmichError {
        status_code,
        message: message.into(),
    }
    .into()
}
fn invalid() -> anyhow::Error {
    error(502, INVALID)
}

fn valid_id(id: &str) -> Result<&str> {
    if !(1..=128).contains(&id.len())
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(error(400, "写真またはアルバムの ID が無効です。"));
    }
    Ok(id)
}

fn response_id(entry: &Value) -> Result<&str> {
    valid_id(entry["id"].as_str().ok_or_else(invalid)?).map_err(|_| invalid())
}

struct Connection {
    base: String,
    key: HeaderValue,
    client: OnceLock<std::result::Result<Client, ()>>,
    version: OnceLock<(u64, u64)>,
    cursors: Mutex<VecDeque<(String, String)>>,
}

/// Cheap clones share the connection pool and server pagination cursors.
#[derive(Clone)]
pub struct ImmichClient {
    pub url: String,
    pub scope: String,
    inner: Arc<Connection>,
}

impl ImmichClient {
    /// Performs no network activity. Pool creation is deferred to the first blocking request.
    pub fn new(url: &str, key: &str) -> Result<Self> {
        let (url, key) = config::credentials(url, key)?;
        let digest = Sha256::new()
            .chain_update(url.as_bytes())
            .chain_update([0])
            .chain_update(key.as_bytes())
            .finalize();
        let scope = format!("{digest:x}")[..24].to_owned();
        let mut key = HeaderValue::from_str(key).map_err(|_| error(400, "API キーが無効です。"))?;
        key.set_sensitive(true);
        let inner = Arc::new(Connection {
            base: url.clone(),
            key,
            client: OnceLock::new(),
            version: OnceLock::new(),
            cursors: Mutex::new(VecDeque::new()),
        });
        Ok(Self { url, scope, inner })
    }

    fn request(&self, method: Method, path: &str) -> Result<RequestBuilder> {
        let http = self
            .inner
            .client
            .get_or_init(|| {
                Client::builder()
                    .no_proxy()
                    .redirect(Policy::none())
                    .connect_timeout(Duration::from_secs(8))
                    .timeout(Duration::from_secs(90))
                    .build()
                    .map_err(|_| ())
            })
            .as_ref()
            .map_err(|_| error(500, "Immich の通信を初期化できません。"))?;
        Ok(http
            .request(method, format!("{}/{path}", self.inner.base))
            .header("x-api-key", self.inner.key.clone())
            .header("Accept-Encoding", "identity"))
    }

    fn send(&self, request: RequestBuilder, permission: &str) -> Result<Response> {
        let response = request.send().map_err(|e| {
            if e.is_timeout() {
                error(504, "Immich との通信がタイムアウトしました。")
            } else {
                error(
                    502,
                    "Immich と通信できません。接続先、ネットワーク、TLS 証明書をご確認ください。",
                )
            }
        })?;
        let code = response.status().as_u16();
        let message = match code {
            200..=299 => return Ok(response),
            300..=399 => {
                "リダイレクトを停止しました。転送先の Immich URL を直接指定してください。".into()
            }
            400 => {
                "Immich が要求を受け付けませんでした。入力内容とバージョンをご確認ください。".into()
            }
            401 => "Immich の API キーが無効です。".into(),
            403 if permission.is_empty() => {
                "Immich のバージョン情報にアクセスできません。サーバーの設定をご確認ください。"
                    .into()
            }
            403 => format!(
                "Immich のアクセス権がありません。API キーの {permission} 権限をご確認ください。"
            ),
            404 => {
                "Immich の項目が見つかりません。サーバー URL とアクセス権をご確認ください。".into()
            }
            413 => "ファイルが Immich またはプロキシのサイズ上限を超えています。".into(),
            429 => "Immich のリクエスト上限に達しました。少し待ってからお試しください。".into(),
            _ => format!("Immich でエラーが発生しました（HTTP {code}）。"),
        };
        Err(error(
            if (400..500).contains(&code) {
                code
            } else {
                502
            },
            message,
        ))
    }

    fn json(&self, request: RequestBuilder, permission: &str) -> Result<Value> {
        let data = body(self.send(request, permission)?, 32 * MIB)?;
        serde_json::from_slice(&data).map_err(|_| invalid())
    }

    fn version(&self) -> Result<(u64, u64)> {
        if let Some(version) = self.inner.version.get() {
            return Ok(*version);
        }
        let data = self.json(self.request(Method::GET, "server/version")?, "")?;
        let major = data["major"].as_u64().ok_or_else(invalid)?;
        let minor = data
            .get("minor")
            .map_or(Some(0), Value::as_u64)
            .ok_or_else(invalid)?;
        Ok(*self.inner.version.get_or_init(|| (major, minor)))
    }
}

/// Apply limits before reading a declared length and during chunked transfers.
fn transfer(
    mut response: Response,
    limit: u64,
    mut consume: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let size = response.content_length();
    if size.is_some_and(|n| n > limit) {
        return Err(error(413, TOO_LARGE));
    }
    let mut received = 0u64;
    let mut buffer = vec![0u8; 128 * 1024];
    loop {
        let n = response
            .read(&mut buffer)
            .map_err(|_| error(502, INTERRUPTED))?;
        if n == 0 {
            break;
        }
        received += n as u64;
        if received > limit {
            return Err(error(413, TOO_LARGE));
        }
        consume(&buffer[..n])?;
    }
    if received == 0 || size.is_some_and(|n| n != received) {
        return Err(error(502, INTERRUPTED));
    }
    Ok(())
}

fn body(response: Response, limit: u64) -> Result<Vec<u8>> {
    let mut result = Vec::new();
    transfer(response, limit, |block| {
        result.extend_from_slice(block);
        Ok(())
    })?;
    Ok(result)
}
