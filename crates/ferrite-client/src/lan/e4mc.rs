use std::{
    net::{SocketAddr, ToSocketAddrs},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone)]
pub enum E4mcEvent {
    Status(String),
    Domain(String),
    Error(String),
}

struct ActiveTunnel {
    port: u16,
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<E4mcEvent>,
}

static TUNNEL: OnceLock<Mutex<Option<ActiveTunnel>>> = OnceLock::new();

fn state() -> &'static Mutex<Option<ActiveTunnel>> {
    TUNNEL.get_or_init(|| Mutex::new(None))
}

fn emit(tx: &mpsc::Sender<E4mcEvent>, ev: E4mcEvent) {
    match &ev {
        E4mcEvent::Status(s) => println!("[e4mc] {s}"),
        E4mcEvent::Domain(d) => println!("[e4mc] Assigned domain: {d}"),
        E4mcEvent::Error(e) => eprintln!("[e4mc] Error: {e}"),
    }
    let _ = tx.send(ev);
}

pub fn start(port: u16) {
    if port == 0 {
        return;
    }
    let Ok(mut guard) = state().lock() else {
        return;
    };
    if let Some(prev) = guard.take() {
        if prev.port == port && !prev.stop.load(Ordering::Relaxed) {
            *guard = Some(prev);
            return;
        }
        prev.stop.store(true, Ordering::Relaxed);
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    emit(&tx, E4mcEvent::Status(format!("Connecting to e4mc relay for port {port}...")));
    let stop_bg = stop.clone();
    std::thread::Builder::new()
        .name("ferrite-e4mc".into())
        .spawn(move || run_tunnel(port, stop_bg, tx))
        .ok();
    *guard = Some(ActiveTunnel { port, stop, rx });
}

pub fn stop() {
    if let Ok(mut guard) = state().lock()
        && let Some(prev) = guard.take()
    {
        prev.stop.store(true, Ordering::Relaxed);
    }
}

pub fn poll() -> Option<E4mcEvent> {
    let mut guard = state().lock().ok()?;
    let active = guard.as_mut()?;
    active.rx.try_recv().ok()
}

fn fetch_best_relay() -> Result<(String, u16), String> {
    let resp = ureq::get("https://broker.e4mc.link/getBestRelay")
        .timeout(Duration::from_secs(5))
        .call()
        .map_err(|e| format!("broker request failed: {e}"))?;
    let body = resp
        .into_string()
        .map_err(|e| format!("broker body read failed: {e}"))?;
    let v: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("broker JSON invalid: {e}"))?;
    let host = v
        .get("host")
        .and_then(|h| h.as_str())
        .ok_or_else(|| format!("broker response missing host: {body}"))?
        .to_owned();
    let port = v.get("port").and_then(|p| p.as_u64()).unwrap_or(25575) as u16;
    Ok((host, port))
}

fn resolve_relay_addrs(host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
    let addrs: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS error for {host}: {e}"))?
        .collect();
    if addrs.is_empty() {
        return Err(format!("could not resolve {host}"));
    }
    let mut v4: Vec<SocketAddr> = addrs.iter().copied().filter(|a| a.is_ipv4()).collect();
    let v6: Vec<SocketAddr> = addrs.into_iter().filter(|a| a.is_ipv6()).collect();
    v4.extend(v6);
    Ok(v4)
}

fn build_quic_client() -> Result<quinn::ClientConfig, String> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let mut tls = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    tls.alpn_protocols = vec![b"quiclime".to_vec()];
    let quic_tls = quinn::crypto::rustls::QuicClientConfig::try_from(tls)
        .map_err(|e| format!("QUIC TLS config error: {e}"))?;
    let mut cfg = quinn::ClientConfig::new(Arc::new(quic_tls));
    let mut transport = quinn::TransportConfig::default();
    transport.keep_alive_interval(Some(Duration::from_secs(10)));
    transport.max_idle_timeout(Some(
        Duration::from_secs(30)
            .try_into()
            .map_err(|e| format!("timeout error: {e}"))?,
    ));
    cfg.transport_config(Arc::new(transport));
    Ok(cfg)
}

fn extract_domain_from_bytes(buf: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(buf);
    for line in text.split(|c: char| c == '\n' || c == '\0' || c.is_control()) {
        let trimmed = line.trim();
        if let Some(start) = trimmed.find('{')
            && let Some(end) = trimmed.rfind('}')
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&trimmed[start..=end])
            && let Some(domain) = v.get("domain").and_then(|d| d.as_str())
        {
            return Some(domain.to_owned());
        }
    }
    None
}

async fn establish_session(
    client_cfg: &quinn::ClientConfig,
    stop: &AtomicBool,
) -> Result<(quinn::Endpoint, quinn::Connection, quinn::SendStream, quinn::RecvStream, String), String> {
    let (host, relay_port) = tokio::task::spawn_blocking(fetch_best_relay)
        .await
        .map_err(|e| format!("relay task panicked: {e}"))??;
    println!("[e4mc] Relay selected: {host}:{relay_port}");

    if stop.load(Ordering::Relaxed) {
        return Err("stopped".into());
    }

    let host_dns = host.clone();
    let addrs = tokio::task::spawn_blocking(move || resolve_relay_addrs(&host_dns, relay_port))
        .await
        .map_err(|e| format!("DNS task panicked: {e}"))??;

    let mut last_err = String::from("no relay addresses");
    for remote_addr in addrs {
        if stop.load(Ordering::Relaxed) {
            return Err("stopped".into());
        }
        let bind_addr: SocketAddr = if remote_addr.is_ipv6() {
            "[::]:0".parse().unwrap()
        } else {
            "0.0.0.0:0".parse().unwrap()
        };
        let mut endpoint = match quinn::Endpoint::client(bind_addr) {
            Ok(ep) => ep,
            Err(e) => {
                last_err = format!("UDP bind failed: {e}");
                continue;
            }
        };
        endpoint.set_default_client_config(client_cfg.clone());

        let connecting = match endpoint.connect(remote_addr, &host) {
            Ok(c) => c,
            Err(e) => {
                last_err = format!("QUIC start failed: {e}");
                continue;
            }
        };

        let conn = match tokio::time::timeout(Duration::from_secs(4), connecting).await {
            Ok(Ok(c)) => c,
            Ok(Err(e)) => {
                last_err = format!("QUIC connect to {remote_addr} failed: {e}");
                continue;
            }
            Err(_) => {
                last_err = format!("QUIC connect to {remote_addr} timed out");
                continue;
            }
        };
        println!("[e4mc] QUIC handshake succeeded with {host} ({remote_addr})");

        let (mut ctrl_send, mut ctrl_recv) = match tokio::time::timeout(Duration::from_secs(3), conn.open_bi()).await {
            Ok(Ok(pair)) => pair,
            Ok(Err(e)) => {
                last_err = format!("control stream failed: {e}");
                conn.close(0u32.into(), b"retry");
                continue;
            }
            Err(_) => {
                last_err = "control stream open timed out".into();
                conn.close(0u32.into(), b"retry");
                continue;
            }
        };

        let json = br#"{"kind":"request_domain_assignment"}"#;
        let mut frame = Vec::with_capacity(1 + json.len());
        frame.push(json.len() as u8);
        frame.extend_from_slice(json);

        if let Err(e) = ctrl_send.write_all(&frame).await {
            last_err = format!("control write failed: {e}");
            conn.close(0u32.into(), b"retry");
            continue;
        }
        let _ = ctrl_send.flush().await;

        let mut buf = [0u8; 2048];
        match tokio::time::timeout(Duration::from_secs(4), ctrl_recv.read(&mut buf)).await {
            Ok(Ok(Some(n))) if n > 0 => {
                let chunk = &buf[..n];
                println!("[e4mc] Control recv ({n}B): {:?}", String::from_utf8_lossy(chunk));
                if let Some(domain) = extract_domain_from_bytes(chunk) {
                    return Ok((endpoint, conn, ctrl_send, ctrl_recv, domain));
                }
                last_err = format!("unexpected control response: {}", String::from_utf8_lossy(chunk));
            }
            Ok(Ok(_)) => {
                last_err = "relay closed control stream".into();
            }
            Ok(Err(e)) => {
                last_err = format!("control stream read error: {e}");
            }
            Err(_) => {
                last_err = "timed out waiting for domain assignment".into();
            }
        }
        conn.close(0u32.into(), b"retry");
    }

    Err(last_err)
}

fn run_tunnel(local_port: u16, stop: Arc<AtomicBool>, tx: mpsc::Sender<E4mcEvent>) {
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            emit(&tx, E4mcEvent::Error(format!("tokio init failed: {e}")));
            return;
        }
    };

    rt.block_on(async move {
        let client_cfg = match build_quic_client() {
            Ok(c) => c,
            Err(e) => {
                emit(&tx, E4mcEvent::Error(e));
                return;
            }
        };

        let mut established = None;
        let mut last_err = String::new();
        for attempt in 1..=3 {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            match establish_session(&client_cfg, &stop).await {
                Ok(res) => {
                    established = Some(res);
                    break;
                }
                Err(e) => {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    last_err = e;
                    eprintln!("[e4mc] Attempt {attempt}/3 failed: {last_err}");
                    if attempt < 3 {
                        tokio::time::sleep(Duration::from_millis(300)).await;
                    }
                }
            }
        }

        let Some((endpoint, conn, ctrl_send, mut ctrl_recv, domain)) = established else {
            emit(&tx, E4mcEvent::Error(last_err));
            return;
        };

        emit(&tx, E4mcEvent::Domain(domain));

        let tx_ctrl = tx.clone();
        let stop_ctrl = stop.clone();
        tokio::spawn(async move {
            let _keep_ctrl_send_alive = ctrl_send;
            let mut buf = [0u8; 2048];
            while !stop_ctrl.load(Ordering::Relaxed) {
                match ctrl_recv.read(&mut buf).await {
                    Ok(Some(n)) if n > 0 => {
                        let chunk = &buf[..n];
                        println!("[e4mc] Control recv ({n}B): {:?}", String::from_utf8_lossy(chunk));
                        if let Some(domain) = extract_domain_from_bytes(chunk) {
                            emit(&tx_ctrl, E4mcEvent::Domain(domain));
                        }
                    }
                    Ok(_) => {
                        if !stop_ctrl.load(Ordering::Relaxed) {
                            emit(&tx_ctrl, E4mcEvent::Error("relay closed control stream".into()));
                        }
                        break;
                    }
                    Err(e) => {
                        if !stop_ctrl.load(Ordering::Relaxed) {
                            emit(&tx_ctrl, E4mcEvent::Error(format!("control stream read error: {e}")));
                        }
                        break;
                    }
                }
            }
        });

        while !stop.load(Ordering::Relaxed) {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(250)) => {}
                incoming = conn.accept_bi() => {
                    match incoming {
                        Ok((mut quic_send, mut quic_recv)) => {
                            tokio::spawn(async move {
                                println!("[e4mc] Incoming player stream opened, connecting to 127.0.0.1:{local_port}...");
                                match tokio::net::TcpStream::connect(("127.0.0.1", local_port)).await {
                                    Ok(mut tcp) => {
                                        let _ = tcp.set_nodelay(true);
                                        let (mut tcp_r, mut tcp_w) = tcp.split();
                                        let c2s = async {
                                            let r = tokio::io::copy(&mut quic_recv, &mut tcp_w).await;
                                            let _ = tokio::io::AsyncWriteExt::shutdown(&mut tcp_w).await;
                                            r
                                        };
                                        let s2c = async {
                                            let r = tokio::io::copy(&mut tcp_r, &mut quic_send).await;
                                            let _ = quic_send.finish();
                                            r
                                        };
                                        let (r1, r2) = tokio::join!(c2s, s2c);
                                        println!("[e4mc] Player stream closed (c2s={r1:?}, s2c={r2:?})");
                                    }
                                    Err(e) => {
                                        eprintln!("[e4mc] Failed to connect to local LAN server on 127.0.0.1:{local_port}: {e}");
                                    }
                                }
                            });
                        }
                        Err(_) => break,
                    }
                }
            }
        }

        conn.close(0u32.into(), b"closed");
        endpoint.wait_idle().await;
    });
}