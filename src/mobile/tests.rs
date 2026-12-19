//! End-to-end checks bind only to the local loopback interface.
use super::*;
use crate::library::Studio;
use std::fs;
use tempfile::TempDir;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tokio_rustls::{
    TlsConnector,
    rustls::{
        ClientConfig, RootCertStore,
        pki_types::{CertificateDer, ServerName},
    },
};

const LOOP: Ipv4Addr = Ipv4Addr::LOCALHOST;
fn app() -> Result<(TempDir, App)> {
    let root = TempDir::new()?;
    fs::create_dir(root.path().join("samples"))?;
    let app = Studio::init(root.path().to_owned(), root.path().join("home"))?;
    Ok((root, app))
}
fn free_port() -> Result<u16> {
    Ok(std::net::TcpListener::bind((LOOP, 0))?.local_addr()?.port())
}

#[test]
fn only_active_tailscale_adapters_with_device_addresses_are_selectable() {
    let host = Ipv4Addr::new(100, 64, 0, 1);
    assert!(tailscale_adapter("Tailscale", true, host));
    assert!(tailscale_adapter(
        "TAILSCALE",
        true,
        Ipv4Addr::new(100, 127, 255, 254)
    ));
    for other in ["Ethernet", "Wi-Fi", "Other Tailscale", "Tailscale VPN"] {
        assert!(!tailscale_adapter(other, true, host));
    }
    assert!(!tailscale_adapter("Tailscale", false, host));
    for ip in [
        "100.63.255.255",
        "100.128.0.0",
        "100.100.100.100",
        "100.100.0.1",
        "100.100.100.1",
        "100.115.92.1",
        "100.115.93.255",
        "100.101.102.103",
        "192.168.1.1",
        "127.0.0.1",
        "8.8.8.8",
    ] {
        let ip = ip.parse().unwrap();
        assert!(!tailscale_adapter("Tailscale", true, ip));
        assert!(!allowed_peer(host, IpAddr::V4(ip)));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_vpn_requires_a_verified_device_ip() {
    let ip = Ipv4Addr::new(100, 72, 1, 2);
    assert!(mac_tunnel("utun12", true, ip, Some(ip)));
    assert!(!mac_tunnel("utun12", true, ip, None));
    assert!(!mac_tunnel("utun12", false, ip, Some(ip)));
    assert!(!mac_tunnel("en0", true, ip, Some(ip)));
    assert!(!mac_tunnel(
        "utun12",
        true,
        ip,
        Some(Ipv4Addr::new(100, 72, 1, 3))
    ));
    assert!(!mac_tunnel("utun12", true, LOOP, Some(LOOP)));
}

#[test]
fn listeners_only_admit_peers_on_the_selected_network() {
    let tailnet = Ipv4Addr::new(100, 72, 1, 2);
    let lan = Ipv4Addr::new(192, 168, 0, 5);
    let phone = IpAddr::V4(Ipv4Addr::new(100, 102, 3, 4));
    let wifi = IpAddr::V4(Ipv4Addr::new(10, 1, 2, 3));
    assert!(allowed_peer(tailnet, phone));
    assert!(!allowed_peer(tailnet, wifi));
    assert!(!allowed_peer(tailnet, LOOP.into()));
    assert!(allowed_peer(lan, wifi));
    assert!(allowed_peer(lan, LOOP.into()));
    assert!(!allowed_peer(lan, phone));
    assert!(allowed_peer(LOOP, LOOP.into()));
    assert!(!allowed_peer(LOOP, wifi));
    assert!(!allowed_peer(LOOP, phone));
    for host in [tailnet, lan, LOOP] {
        assert!(!allowed_peer(host, "203.0.113.5".parse().unwrap()));
        assert!(!allowed_peer(host, "::1".parse().unwrap()));
    }
}

#[test]
fn desktop_lists_local_tailscale_hosts_without_starting_a_listener() -> Result<()> {
    let (_root, s) = app()?;
    let hub = Arc::new(Hub {
        path: s.home.join("mobile.dat"),
        config: Mutex::default(),
        app: s,
    });
    let info = hub.control(&json!({"action":"status"}))?;
    let options = info["hosts"].as_array().unwrap();
    let tailscale = info["tailscaleHosts"].as_array().unwrap();
    assert_eq!(info["enabled"], false);
    assert_eq!(options.last(), Some(&json!(LOOP)));
    for ip in tailscale {
        assert!(options.contains(ip));
        assert!(tailnet_ip(ip.as_str().unwrap().parse()?));
    }
    if let Ok(expected) = std::env::var("LUMEN_TEST_TAILSCALE_HOST") {
        assert!(tailscale.contains(&json!(expected)));
    }
    assert!(!hub.path.exists());
    Ok(())
}

#[test]
fn allowlist_never_exposes_desktop_configuration() {
    for path in [
        "/",
        "/api/connect",
        "/api/disconnect",
        "/api/cache/clear",
        "/static/app.js",
        "/api/mobile",
        "/api/%6Dobile",
        "/api/photo/foo/../mobile",
    ] {
        assert!(!allowed(&Method::GET, path));
        assert!(!allowed(&Method::POST, path));
    }
    assert!(allowed(&Method::GET, "/api/photos"));
    assert!(allowed(&Method::GET, "/api/thumb/i001"));
    assert!(allowed(&Method::POST, "/api/import"));
    assert!(allowed(&Method::POST, "/api/render/s00"));
    assert!(!allowed(&Method::DELETE, "/api/photos"));
}

#[tokio::test]
async fn rejects_nonlocal_binds_and_expired_or_rotated_invitations() -> Result<()> {
    let (_root, s) = app()?;
    let hub = Arc::new(Hub {
        path: s.home.join("mobile.dat"),
        config: Mutex::default(),
        app: s,
    });
    let status = hub.control(&json!({"action":"status"}))?;
    assert_eq!(status["enabled"], false);
    assert!(status["invite"].is_null());
    assert!(!hub.path.exists());
    for host in [
        "0.0.0.0",
        "255.255.255.255",
        "192.0.2.1",
        "100.100.100.100",
        "::",
        "localhost",
        "example.invalid",
    ] {
        assert!(hub.control(&json!({"action":"start","host":host})).is_err());
    }
    for port in [0, 22, 65536] {
        assert!(
            hub.control(&json!({"action":"start","host":LOOP,"port":port}))
                .is_err()
        );
    }
    let start = hub.control(&json!({"action":"start","host":LOOP,"port":free_port()?}))?;
    let session = Session {
        hub: hub.clone(),
        generation: 1,
        host: LOOP,
    };
    let code = text(&start["invite"], "url").rsplit('~').next().unwrap();
    let next = hub.control(&json!({"action":"invite"}))?;
    assert!(session.pair(&json!({"code":code})).is_err());
    hub.config
        .lock()
        .running
        .as_mut()
        .unwrap()
        .invite
        .as_mut()
        .unwrap()
        .started -= TTL;
    let expired = text(&next["invite"], "url").rsplit('~').next().unwrap();
    assert!(session.pair(&json!({"code":expired})).is_err());
    assert!(hub.control(&json!({"action":"status"}))?["invite"].is_null());
    hub.control(&json!({"action":"stop"}))?;
    assert!(hub.control(&json!({"action":"invite"})).is_err());
    Ok(())
}

async fn request(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    path: &str,
    post: Option<V>,
    extra: &str,
) -> Result<(u16, V)> {
    let method = if post.is_some() { "POST" } else { "GET" };
    let body = post.map(|v| v.to_string()).unwrap_or_default();
    stream.write_all(format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\n\r\n{body}",body.len()).as_bytes()).await?;
    let mut buf = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut buf)).await??;
    let response = std::str::from_utf8(&buf)?;
    let (headers, body) = response
        .split_once("\r\n\r\n")
        .context("missing HTTP headers")?;
    Ok((headers[9..12].parse()?, serde_json::from_str(body)?))
}

struct Pinned {
    port: u16,
    connector: TlsConnector,
    pin: String,
}
impl Pinned {
    fn new(s: &App, pin: &str, port: u16) -> Result<Self> {
        let profile: V = serde_json::from_slice(&lumen_immich::decrypt_local(&fs::read(
            s.home.join("mobile.dat"),
        )?)?)?;
        let bytes: Vec<u8> = serde_json::from_value(profile["certificate"].clone())?;
        let mut trust = RootCertStore::empty();
        trust.add(CertificateDer::from(bytes))?;
        #[expect(deprecated, reason = "match server crypto provider for the test")]
        let provider = tokio_rustls::rustls::crypto::ring::default_provider();
        let tls = ClientConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(trust)
            .with_no_client_auth();
        Ok(Self {
            port,
            connector: TlsConnector::from(Arc::new(tls)),
            pin: pin.to_owned(),
        })
    }
    async fn call(&self, path: &str, body: Option<V>, extra: &str) -> Result<(u16, V)> {
        let tcp = TcpStream::connect((LOOP, self.port)).await?;
        let secure = self
            .connector
            .connect(ServerName::IpAddress(LOOP.into()), tcp)
            .await?;
        let cert = &secure.get_ref().1.peer_certificates().unwrap()[0];
        assert_eq!(self.pin, hash(cert));
        request(secure, path, body, extra).await
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pair_over_tls_require_auth_revoke_and_restore_after_restart() -> Result<()> {
    let (_root, s) = app()?;
    let desktop = TcpListener::bind((LOOP, 0)).await?;
    let addr = desktop.local_addr()?;
    let router = crate::routes(s.clone(), super::hub(s.clone()));
    let server = tokio::spawn(async move { axum::serve(desktop, router).await });
    let control = |body: V| async move {
        let (status, v) = request(
            TcpStream::connect(addr).await?,
            "/api/mobile",
            Some(body),
            "X-Lumen: 1\r\n",
        )
        .await?;
        ensure!(status == 200, "desktop response {status} {v}");
        anyhow::Ok(v)
    };
    let port = free_port()?;
    let start = control(json!({"action":"start","host":LOOP,"port":port})).await?;
    assert_eq!(start["enabled"], true);
    assert!(text(&start["invite"], "qr").starts_with("data:image/svg+xml;base64,"));
    let url = text(&start["invite"], "url");
    let fields: Vec<_> = url.split('~').collect();
    assert_eq!(fields.len(), 5);
    assert_eq!(fields[0], "lumen://pair#v1");
    assert_eq!(fields[1], "127.0.0.1");
    assert_eq!(fields[2], port.to_string());
    assert_eq!(fields[3], start["fingerprint"]);
    assert_eq!(fields[4].len(), 32);
    let mut client = Pinned::new(&s, fields[3], port)?;
    assert_eq!(client.call("/api/status", None, "").await?.0, 401);
    assert_eq!(
        client
            .call("/api/pair", Some(json!({"code":"invalid"})), "")
            .await?
            .0,
        401
    );
    let pair = Some(json!({"code":fields[4],"name":"電話\n 1"}));
    let (ok, response) = client.call("/api/pair", pair.clone(), "").await?;
    assert_eq!(ok, 200);
    let token = text(&response, "token");
    assert_eq!(token.len(), 64);
    let auth = format!("Authorization: Bearer {token}\r\nX-Lumen: 1\r\n");
    assert_eq!(client.call("/api/pair", pair, "").await?.0, 401);
    assert_eq!(
        client
            .call(
                "/api/status",
                None,
                &format!("Authorization: Bearer {token}\r\n")
            )
            .await?
            .0,
        401
    );
    assert_eq!(
        client
            .call(
                "/api/status",
                None,
                &format!("Origin: http://example.invalid\r\n{auth}")
            )
            .await?
            .0,
        403
    );
    assert_eq!(
        client
            .call("/api/mobile", Some(json!({"action":"invite"})), &auth)
            .await?
            .0,
        403
    );
    let (status, remote) = client.call("/api/status", None, &auth).await?;
    assert_eq!(status, 200);
    assert_eq!(remote["url"], "");
    assert_eq!(remote["mobile"], true);
    assert_eq!(remote["mobileNetwork"], "lan");
    let local = control(json!({"action":"status"})).await?;
    assert!(local["invite"].is_null());
    assert_eq!(local["devices"][0]["name"], "電話 1");
    assert!(!local.to_string().contains(token));
    let file = s.home.join("mobile.dat");
    let plain = lumen_immich::decrypt_local(&fs::read(&file)?)?;
    assert!(!std::str::from_utf8(&plain)?.contains(token));
    control(json!({"action":"stop"})).await?;
    server.abort();
    let _ = server.await;
    // New desktop controller, same user and encrypted profile.
    let hub = Arc::new(Hub {
        path: file,
        config: Mutex::default(),
        app: s,
    });
    assert_eq!(hub.control(&json!({"action":"status"}))?["enabled"], false);
    client.port = free_port()?;
    let restarted = hub.control(&json!({"action":"start","host":LOOP,"port":client.port}))?;
    assert_eq!(restarted["fingerprint"], start["fingerprint"]);
    assert_eq!(
        client
            .call("/api/photos?source=sample", None, &auth)
            .await?
            .0,
        200
    );
    hub.control(&json!({"action":"revoke","id":local["devices"][0]["id"]}))?;
    assert_eq!(client.call("/api/status", None, &auth).await?.0, 401);
    let new_code = text(&restarted["invite"], "url")
        .rsplit('~')
        .next()
        .unwrap();
    let (_, registered) = client
        .call("/api/pair", Some(json!({"code":new_code})), "")
        .await?;
    let self_auth = format!(
        "Authorization: Bearer {}\r\nX-Lumen: 1\r\n",
        text(&registered, "token")
    );
    assert_eq!(
        client
            .call("/api/unpair", Some(json!({})), &self_auth)
            .await?
            .0,
        200
    );
    assert_eq!(client.call("/api/status", None, &self_auth).await?.0, 401);
    hub.control(&json!({"action":"stop"}))?;
    Ok(())
}
