use super::*;
use hyper::server::conn::http1;
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use tokio::{
    net::TcpListener,
    task::JoinSet,
    time::{sleep, timeout},
};

// The JoinSet owns all sockets. Stopping sharing aborts the accept loop and
// drops the set, including any idle keepalive or in-flight TLS connections.
pub(super) async fn serve(listener: TcpListener, tls: TlsAcceptor, session: Session) {
    let _keep_desktop_alive = Activity::new();
    let host = session.host;
    let is_tailnet = tailnet_ip(host);
    let router = router(session);
    let mut connections = JoinSet::new();
    let mut check_tunnel = tokio::time::interval(Duration::from_secs(3));
    loop {
        while connections.try_join_next().is_some() {}
        let incoming = tokio::select! {
            // Drop open connections even while the desktop control panel is closed.
            _ = check_tunnel.tick(), if is_tailnet => {
                if !tokio::task::spawn_blocking(hosts)
                    .await
                    .is_ok_and(|(_, tailscale)| tailscale.contains(&host))
                {
                    return;
                }
                continue;
            }
            result = listener.accept() => result,
        };
        let Ok((socket, remote)) = incoming else {
            sleep(Duration::from_millis(200)).await;
            continue;
        };
        if connections.len() >= 32 || !allowed_peer(host, remote.ip()) {
            continue;
        }
        let tls = tls.clone();
        let handler = TowerToHyperService::new(router.clone());
        connections.spawn(async move {
            let Ok(Ok(stream)) = timeout(Duration::from_secs(6), tls.accept(socket)).await else {
                return;
            };
            let conn = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(Duration::from_secs(15))
                .max_buf_size(64 * 1024)
                .serve_connection(TokioIo::new(stream), handler);
            let _ = timeout(Duration::from_secs(1800), conn).await;
        });
    }
}
