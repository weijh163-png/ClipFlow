use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use native_tls::{Identity, Protocol, TlsAcceptor};
use qrcodegen::{QrCode, QrCodeEcc, QrSegment};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{Manager, WebviewWindow};

const PORT: u16 = 39441;
const PAIR_SECONDS: u64 = 120;
const COOKIE_AGE: i64 = 30 * 24 * 3600;
const MAX_CARDS: usize = 30;
const WEB_DIR: &str = "手机摘要";

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    code: String,
    name: String,
    price: Option<f64>,
    ceiling: Option<f64>,
    ratio: Option<f64>,
    reason: String,
    observed: String,
}

impl Card {
    fn valid(&self) -> bool {
        self.code.len() == 6
            && self.code.bytes().all(|byte| byte.is_ascii_digit())
            && self.name.chars().count() <= 64
            && self.reason.chars().count() <= 120
            && self.observed.len() <= 64
            && [self.price, self.ceiling, self.ratio]
                .into_iter()
                .flatten()
                .all(f64::is_finite)
    }

    fn snapshot_text(&self) -> String {
        let number = |value: Option<f64>, unit: &str| {
            value.map_or_else(|| "暂无".into(), |n| format!("{n:.2}{unit}"))
        };
        let line = |value: &str| value.split_whitespace().collect::<Vec<_>>().join(" ");
        format!(
            "{} {}\n参考价 {}\n买入上限 {}\n净值博率 {}\n{}\n数据时间 {}",
            line(&self.name),
            self.code,
            number(self.price, " 元"),
            number(self.ceiling, " 元"),
            number(self.ratio, " 倍"),
            line(&self.reason),
            if self.observed.trim().is_empty() {
                "暂无".into()
            } else {
                line(&self.observed)
            },
        )
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct Session {
    hash: [u8; 32],
    until: i64,
}

struct Pairing {
    token: String,
    deadline: Instant,
    requested: bool,
    approved: bool,
}

#[derive(Default)]
struct Contents {
    pairing: Option<Pairing>,
    session: Option<Session>,
    cards: BTreeMap<String, Card>,
}

struct Host {
    authority: String,
    origin: String,
    database: PathBuf,
    contents: Mutex<Contents>,
    stop: AtomicBool,
    connections: AtomicUsize,
}

#[derive(Default)]
pub struct MobileState(Mutex<Option<Arc<Host>>>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    address: Option<String>,
    url: Option<String>,
    paired: bool,
    pending: Option<String>,
    count: usize,
}

#[derive(Serialize)]
pub struct Invitation {
    url: String,
    svg: String,
    code: String,
}

fn validate_window(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == super::WINDOW {
        Ok(())
    } else {
        Err("请从股票研判窗口管理手机摘要。".into())
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn address_hint() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    match ip {
        std::net::IpAddr::V4(ip) if ip.is_private() => Some(ip.to_string()),
        _ => None,
    }
}

fn stored_session(path: &Path) -> Result<Option<Session>, String> {
    let conn = rusqlite::Connection::open(path).map_err(super::err)?;
    conn.execute_batch("CREATE TABLE IF NOT EXISTS pairing(id INTEGER PRIMARY KEY CHECK(id=1), session TEXT NOT NULL)")
        .map_err(super::err)?;
    use rusqlite::OptionalExtension;
    let value = conn
        .query_row("SELECT session FROM pairing WHERE id=1", [], |row| {
            row.get::<_, String>(0)
        })
        .optional()
        .map_err(super::err)?;
    value
        .map(|s| serde_json::from_str(&s).map_err(super::err))
        .transpose()
}

fn save_session(path: &Path, session: Option<&Session>) -> Result<(), String> {
    let conn = rusqlite::Connection::open(path).map_err(super::err)?;
    if let Some(session) = session {
        conn.execute(
            "INSERT OR REPLACE INTO pairing VALUES (1,?1)",
            [serde_json::to_string(session).map_err(super::err)?],
        )
    } else {
        conn.execute("DELETE FROM pairing WHERE id=1", [])
    }
    .map(|_| ())
    .map_err(super::err)
}

fn status(host: Option<&Host>) -> Status {
    let contents = host.map(|h| h.contents.lock().unwrap());
    let pairing = contents
        .as_ref()
        .and_then(|state| state.pairing.as_ref())
        .filter(|pair| pair.requested && Instant::now() < pair.deadline);
    Status {
        address: address_hint(),
        url: host.map(|h| format!("{}/", h.origin)),
        paired: contents
            .as_ref()
            .and_then(|s| s.session.as_ref())
            .is_some_and(|s| s.until > now()),
        pending: pairing.map(|pair| pair.token[..6].to_uppercase()),
        count: contents.as_ref().map_or(0, |state| state.cards.len()),
    }
}

fn active(window: &WebviewWindow) -> Result<Arc<Host>, String> {
    validate_window(window)?;
    window
        .state::<MobileState>()
        .0
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "手机摘要服务尚未启动。".into())
}

#[tauri::command]
pub fn stock_mobile_status(window: WebviewWindow) -> Result<Status, String> {
    validate_window(&window)?;
    Ok(status(
        window.state::<MobileState>().0.lock().unwrap().as_deref(),
    ))
}

#[tauri::command]
pub async fn stock_mobile_start(
    window: WebviewWindow,
    address: String,
    hostname: String,
    certificate: PathBuf,
    password: String,
) -> Result<Status, String> {
    validate_window(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = window.state::<MobileState>();
        let mut current = state.0.lock().unwrap();
        if current.is_some() {
            return Err("手机摘要服务已运行。请先停止，再修改连接设置。".into());
        }
        let ip: Ipv4Addr = address
            .trim()
            .parse()
            .map_err(|_| "请输入本机的局域网 IPv4 地址。")?;
        if !ip.is_private() {
            return Err("请使用本机的局域网私有 IPv4 地址。".into());
        }
        let name = hostname.trim();
        if name.is_empty()
            || name.len() > 253
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-')
        {
            return Err("请输入证书对应的主机名或 IP，不带网址、端口或路径。".into());
        }
        let authority = format!("{}:{PORT}", name.to_ascii_lowercase());
        let metadata = fs::metadata(&certificate).map_err(super::err)?;
        if !metadata.is_file() || metadata.len() > 512 * 1024 {
            return Err("请选择有效的 PFX / P12 证书文件。".into());
        }
        let bytes = fs::read(certificate).map_err(super::err)?;
        let identity = Identity::from_pkcs12(&bytes, &password)
            .map_err(|_| "无法读取 PFX / P12 证书，请检查文件和密码。")?;
        let tls = TlsAcceptor::builder(identity)
            .min_protocol_version(Some(Protocol::Tlsv12))
            .build()
            .map_err(super::err)?;
        let path = super::root(window.app_handle())?.join(WEB_DIR);
        fs::create_dir_all(&path).map_err(super::err)?;
        let database = path.join("pairing.db");
        let session = stored_session(&database)?;
        let listener = TcpListener::bind(SocketAddrV4::new(ip, PORT))
            .map_err(|e| format!("无法监听 {ip}:{PORT}：{e}"))?;
        listener.set_nonblocking(true).map_err(super::err)?;
        let host = Arc::new(Host {
            origin: format!("https://{authority}"),
            authority,
            database,
            contents: Mutex::new(Contents {
                session,
                ..Default::default()
            }),
            stop: AtomicBool::new(false),
            connections: AtomicUsize::new(0),
        });
        let server = host.clone();
        thread::Builder::new()
            .name("stock-mobile".into())
            .spawn(move || serve(listener, tls, server))
            .map_err(super::err)?;
        let summary = status(Some(&host));
        *current = Some(host);
        Ok(summary)
    })
    .await
    .map_err(super::err)?
}

#[tauri::command]
pub fn stock_mobile_stop(window: WebviewWindow) -> Result<(), String> {
    validate_window(&window)?;
    if let Some(host) = window.state::<MobileState>().0.lock().unwrap().take() {
        host.stop.store(true, Ordering::Release);
    }
    Ok(())
}

#[tauri::command]
pub fn stock_mobile_invite(window: WebviewWindow) -> Result<Invitation, String> {
    let host = active(&window)?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    let url = format!("{}/#{}", host.origin, token);
    let qr = QrCode::encode_text(&url, QrCodeEcc::Medium).map_err(super::err)?;
    let svg = qr_svg(qr);
    let code = token[..6].to_uppercase();
    host.contents.lock().unwrap().pairing = Some(Pairing {
        token,
        deadline: Instant::now() + Duration::from_secs(PAIR_SECONDS),
        requested: false,
        approved: false,
    });
    Ok(Invitation { url, svg, code })
}

#[tauri::command]
pub fn stock_mobile_snapshot_qr(window: WebviewWindow, card: Card) -> Result<String, String> {
    validate_window(&window)?;
    if !card.valid() || card.observed.trim().is_empty() {
        return Err("请先取得带数据时间的个股研判摘要。".into());
    }
    snapshot_svg(&format!("{}\n研判快照，仅供参考", card.snapshot_text()))
}

#[tauri::command]
pub async fn stock_mobile_snapshot_pages(
    window: WebviewWindow,
    cards: Vec<Card>,
) -> Result<Vec<String>, String> {
    validate_window(&window)?;
    if cards.is_empty() || cards.len() > MAX_CARDS || cards.iter().any(|card| !card.valid()) {
        return Err("请先勾选要扫码查看的股票。".into());
    }
    // Keep two text summaries per code so the displayed modules are large enough to scan.
    tauri::async_runtime::spawn_blocking(move || {
        cards
            .chunks(2)
            .map(|batch| {
                let text = batch
                    .iter()
                    .map(Card::snapshot_text)
                    .collect::<Vec<_>>()
                    .join("\n\n");
                snapshot_svg(&format!("{text}\n研判快照，仅供参考"))
            })
            .collect()
    })
    .await
    .map_err(super::err)?
}

fn snapshot_svg(text: &str) -> Result<String, String> {
    let segments = [
        QrSegment::make_eci(26),
        QrSegment::make_bytes(text.as_bytes()),
    ];
    QrCode::encode_segments(&segments, QrCodeEcc::Medium)
        .map(qr_svg)
        .map_err(super::err)
}

fn qr_svg(qr: QrCode) -> String {
    let side = qr.size() + 8;
    let mut svg = format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {side} {side}' shape-rendering='crispEdges'><rect width='{side}' height='{side}' fill='white'/><path d='");
    for y in 0..qr.size() {
        for x in 0..qr.size() {
            if qr.get_module(x, y) {
                svg.push_str(&format!("M{} {}h1v1h-1z", x + 4, y + 4));
            }
        }
    }
    svg.push_str("'/></svg>");
    svg
}

#[tauri::command]
pub fn stock_mobile_approve(window: WebviewWindow, code: String) -> Result<(), String> {
    let host = active(&window)?;
    let mut contents = host.contents.lock().unwrap();
    let pairing = contents
        .pairing
        .as_mut()
        .filter(|p| {
            Instant::now() < p.deadline && p.requested && p.token[..6].eq_ignore_ascii_case(&code)
        })
        .ok_or("没有待确认的手机，或二维码已经过期。")?;
    pairing.approved = true;
    Ok(())
}

#[tauri::command]
pub fn stock_mobile_revoke(window: WebviewWindow) -> Result<(), String> {
    let host = active(&window)?;
    let mut contents = host.contents.lock().unwrap();
    save_session(&host.database, None)?;
    contents.session = None;
    contents.pairing = None;
    Ok(())
}

#[tauri::command]
pub fn stock_mobile_cards(window: WebviewWindow, cards: Vec<Card>) -> Result<(), String> {
    let host = active(&window)?;
    if cards.len() > MAX_CARDS || cards.iter().any(|card| !card.valid()) {
        return Err("摘要字段超出允许范围。".into());
    }
    host.contents.lock().unwrap().cards = cards.into_iter().map(|c| (c.code.clone(), c)).collect();
    Ok(())
}

fn serve(listener: TcpListener, tls: TlsAcceptor, host: Arc<Host>) {
    while !host.stop.load(Ordering::Acquire) {
        let (stream, peer) = match listener.accept() {
            Ok(pair) => pair,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(40));
                continue;
            }
            Err(_) => break,
        };
        if !matches!(peer.ip(), std::net::IpAddr::V4(ip) if ip.is_private()) {
            continue;
        }
        if host.connections.fetch_add(1, Ordering::AcqRel) >= 8 {
            host.connections.fetch_sub(1, Ordering::AcqRel);
            continue;
        }
        let client_host = host.clone();
        let tls = tls.clone();
        let worker = thread::Builder::new()
            .name("stock-mobile-client".into())
            .spawn(move || {
                client(stream, &tls, &client_host);
                client_host.connections.fetch_sub(1, Ordering::AcqRel);
            });
        if worker.is_err() {
            host.connections.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

fn client(socket: TcpStream, tls: &TlsAcceptor, host: &Host) {
    let timeout = Some(Duration::from_secs(2));
    if socket.set_nonblocking(false).is_err()
        || socket.set_read_timeout(timeout).is_err()
        || socket.set_write_timeout(timeout).is_err()
    {
        return;
    }
    let Ok(mut stream) = tls.accept(socket) else {
        return;
    };
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut data = [0; 8192];
    let mut used = 0;
    while used < data.len() && Instant::now() < deadline {
        let Ok(count) = stream.read(&mut data[used..]) else {
            return;
        };
        if count == 0 {
            return;
        }
        used += count;
        if data[..used].windows(4).any(|chunk| chunk == b"\r\n\r\n") {
            break;
        }
    }
    let mut headers = [httparse::EMPTY_HEADER; 32];
    let mut request = httparse::Request::new(&mut headers);
    if !matches!(
        request.parse(&data[..used]),
        Ok(httparse::Status::Complete(_))
    ) {
        return;
    }
    let response = route(host, &request);
    let cookie = response.cookie.as_deref().unwrap_or("");
    let head = format!("HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'\r\n{}\r\n", response.status, response.media, response.body.len(), cookie);
    let _ = stream
        .write_all(head.as_bytes())
        .and_then(|_| stream.write_all(response.body.as_bytes()));
    let _ = stream.shutdown();
}

struct Response {
    status: &'static str,
    media: &'static str,
    body: String,
    cookie: Option<String>,
}

fn page(status: &'static str, media: &'static str, body: impl Into<String>) -> Response {
    Response {
        status,
        media,
        body: body.into(),
        cookie: None,
    }
}

fn json(status: &'static str, body: impl Into<String>) -> Response {
    page(status, "application/json; charset=utf-8", body)
}

fn same_secret(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |diff, (x, y)| diff | (x ^ y)) == 0
}

fn route(host: &Host, request: &httparse::Request<'_, '_>) -> Response {
    let header = |name: &str| {
        request
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .and_then(|h| std::str::from_utf8(h.value).ok())
    };
    if host.stop.load(Ordering::Acquire) || header("Host") != Some(host.authority.as_str()) {
        return json("403 Forbidden", "{}");
    }
    match (request.method, request.path) {
        (Some("GET"), Some("/")) => page(
            "200 OK",
            "text/html; charset=utf-8",
            include_str!("mobile/index.html"),
        ),
        (Some("GET"), Some("/page.css")) => page(
            "200 OK",
            "text/css; charset=utf-8",
            include_str!("mobile/page.css"),
        ),
        (Some("GET"), Some("/page.js")) => page(
            "200 OK",
            "text/javascript; charset=utf-8",
            include_str!("mobile/page.js"),
        ),
        (Some("GET"), Some("/api/cards")) => {
            let token = header("Cookie")
                .unwrap_or("")
                .split(';')
                .map(str::trim)
                .find_map(|part| part.strip_prefix("__Host-stock_mobile="));
            let contents = host.contents.lock().unwrap();
            if !token
                .zip(contents.session.as_ref())
                .is_some_and(|(token, s)| {
                    s.until > now() && same_secret(&Sha256::digest(token), &s.hash)
                })
            {
                return json("401 Unauthorized", "{}");
            }
            json(
                "200 OK",
                serde_json::to_string(&contents.cards.values().collect::<Vec<_>>())
                    .unwrap_or_else(|_| "[]".into()),
            )
        }
        (Some("POST"), Some("/api/pair")) if header("Origin") == Some(host.origin.as_str()) => {
            let token = header("X-Pair-Code").unwrap_or("");
            let mut contents = host.contents.lock().unwrap();
            let Some(pair) = contents.pairing.as_mut().filter(|p| {
                p.deadline > Instant::now() && same_secret(p.token.as_bytes(), token.as_bytes())
            }) else {
                return json("403 Forbidden", "{}");
            };
            pair.requested = true;
            if !pair.approved {
                return json("202 Accepted", "{}");
            }
            let token = format!(
                "{}{}",
                uuid::Uuid::new_v4().simple(),
                uuid::Uuid::new_v4().simple()
            );
            let session = Session {
                hash: Sha256::digest(&token).into(),
                until: now() + COOKIE_AGE,
            };
            if save_session(&host.database, Some(&session)).is_err() {
                return json("500 Internal Server Error", "{}");
            }
            contents.session = Some(session);
            contents.pairing = None;
            let mut response = json("200 OK", "{}");
            response.cookie = Some(format!("Set-Cookie: __Host-stock_mobile={token}; Path=/; Max-Age={COOKIE_AGE}; Secure; HttpOnly; SameSite=Strict\r\n"));
            response
        }
        _ => json("404 Not Found", "{}"),
    }
}
