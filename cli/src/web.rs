//! `gloss web`: the loopback bridge that lets a web page (Gloss in the Vision
//! browser) use the daemon. It is one more client of the daemon, like the
//! Claude Code plugin: documents, change marks and the seen store are shared
//! with Gloss.app and the pane.
//!
//! Security (SPECIFICATION §8, decision 0012):
//! - bound to 127.0.0.1 only;
//! - every request must name this server in `Host` (stops DNS rebinding);
//! - `GET /` sets a per-launch session cookie (HttpOnly, SameSite=Strict); every
//!   API request needs it, and a POST also needs a matching `Origin`;
//! - `/rpc` forwards an allowlist of methods only;
//! - `/img` serves only images the core listed in a window this client received;
//! - pages get a strict Content-Security-Policy; document text is never logged.

use crate::daemon;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

const RPC_METHODS: &[&str] = &[
    "hello", "open", "window", "outline", "progress", "search", "block", "tasks", "refresh", "toggle_task", "set_status", "edit",
    "subscribe", "unsubscribe", "seen", "close",
];
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; \
                   connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";
const MAX_HEADER: usize = 16 * 1024;
const MAX_BODY: usize = 1 << 20;
const MAX_IMAGE: u64 = 64 << 20;
const MAX_RECENT: usize = 30;

struct Web {
    port: u16,
    ui: PathBuf,
    token: String,
    /// Per client: the image files the core listed in a window it received.
    images: Mutex<HashMap<String, HashSet<String>>>,
    recent: Mutex<Vec<String>>,
    recent_file: PathBuf,
}

struct Req {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

/// `gloss web [--port N] [--ui DIR]`. Port 0 picks a free port; the first line
/// on stdout is always `listening on http://127.0.0.1:<port>/`.
pub fn run(port: u16, ui: PathBuf) -> io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let port = listener.local_addr()?.port();
    let recent_file = recent_path();
    let recent = fs_read_recent(&recent_file);
    let web = Arc::new(Web { port, ui, token: random_token()?, images: Mutex::new(HashMap::new()), recent: Mutex::new(recent), recent_file });
    println!("listening on http://127.0.0.1:{port}/");
    io::stdout().flush()?;
    for conn in listener.incoming() {
        let Ok(conn) = conn else { continue };
        let web = Arc::clone(&web);
        thread::spawn(move || {
            let _ = conn.set_read_timeout(Some(Duration::from_secs(30)));
            let mut r = BufReader::new(conn);
            if let Ok(req) = read_req(&mut r) {
                let _ = handle(&web, req, r.into_inner());
            }
        });
    }
    Ok(())
}

fn handle(web: &Web, req: Req, mut s: TcpStream) -> io::Result<()> {
    let host = req.headers.get("host").map(String::as_str).unwrap_or("");
    let p = web.port;
    if ![format!("127.0.0.1:{p}"), format!("localhost:{p}"), format!("[::1]:{p}")].iter().any(|h| h == host) {
        return reply(&mut s, 421, "text/plain", b"wrong host", &[]);
    }
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/_vision/health") => json_reply(&mut s, 200, &json!({"id": "gloss", "name": "Gloss"})),
        ("GET", "/") | ("GET", "/index.html") => {
            let cookie = format!("gloss_session={}; HttpOnly; SameSite=Strict; Path=/", web.token);
            static_file(web, &mut s, "index.html", &[("Set-Cookie", cookie.as_str())])
        }
        ("GET", path) if !path.starts_with("/api/") => static_file(web, &mut s, path.trim_start_matches('/'), &[]),
        (method, path) => {
            if !authorised(web, &req) {
                return reply(&mut s, 403, "text/plain", b"forbidden", &[]);
            }
            match (method, path) {
                ("POST", "/api/rpc") => rpc(web, &req, &mut s),
                ("GET", "/api/events") => events(web, &req, s),
                ("GET", "/api/img") => image(web, &req, &mut s),
                ("GET", "/api/recent") => {
                    let list: Vec<String> = web.recent.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    json_reply(&mut s, 200, &json!(list.into_iter().filter(|p| Path::new(p).is_file()).collect::<Vec<_>>()))
                }
                ("POST", "/api/open") => open_external(&req, &mut s),
                ("GET", "/api/files") => files(&req, &mut s),
                ("POST", "/api/reveal") => reveal(&req, &mut s),
                ("POST", "/api/new") => new_document(&req, &mut s),
                _ => reply(&mut s, 404, "text/plain", b"not found", &[]),
            }
        }
    }
}

/// The session cookie, plus a matching Origin on anything but GET.
fn authorised(web: &Web, req: &Req) -> bool {
    let cookie_ok = req
        .headers
        .get("cookie")
        .map(|c| c.split(';').any(|kv| kv.trim().strip_prefix("gloss_session=").is_some_and(|v| same(v.as_bytes(), web.token.as_bytes()))))
        .unwrap_or(false);
    if !cookie_ok {
        return false;
    }
    if req.method == "GET" {
        return true;
    }
    let p = web.port;
    matches!(req.headers.get("origin"), Some(o) if *o == format!("http://127.0.0.1:{p}") || *o == format!("http://localhost:{p}"))
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn client_id(raw: Option<&String>) -> Option<String> {
    let c = raw?;
    (c.len() >= 8 && c.len() <= 64 && c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')).then(|| format!("web-{c}"))
}

fn rpc(web: &Web, req: &Req, s: &mut TcpStream) -> io::Result<()> {
    let Ok(body) = serde_json::from_slice::<Value>(&req.body) else { return reply(s, 400, "text/plain", b"bad json", &[]) };
    let Some(client) = client_id(body.get("client").and_then(Value::as_str).map(str::to_string).as_ref()) else {
        return reply(s, 400, "text/plain", b"bad client", &[]);
    };
    let method = body.get("method").and_then(Value::as_str).unwrap_or("");
    if !RPC_METHODS.contains(&method) {
        return reply(s, 400, "text/plain", b"method not allowed", &[]);
    }
    let mut params = body.get("params").cloned().unwrap_or(json!({}));
    // A path typed as ~/… means the home folder.
    if let (Some(p), Some(home)) = (params.get("path").and_then(Value::as_str).and_then(|p| p.strip_prefix("~/")).map(str::to_string), std::env::var_os("HOME")) {
        params["path"] = json!(Path::new(&home).join(p).to_string_lossy());
    }
    let resp = match daemon::rpc(method, params.clone(), &client) {
        Ok(v) => v,
        Err(e) => return reply(s, 502, "text/plain", format!("daemon: {e}").as_bytes(), &[]),
    };
    if let Some(result) = resp.get("result") {
        if method == "open" {
            if let Some(path) = result.get("path").and_then(Value::as_str) {
                remember(web, path);
            }
        }
        if method == "window" {
            if let Some(imgs) = result.get("images").and_then(Value::as_array) {
                let mut all = web.images.lock().unwrap_or_else(|e| e.into_inner());
                let set = all.entry(client.clone()).or_default();
                for p in imgs.iter().filter_map(|i| i.get("path").and_then(Value::as_str)) {
                    set.insert(p.to_string());
                }
            }
        }
    }
    json_reply(s, 200, &resp)
}

/// Server-Sent Events: the daemon's notification stream for this client. When
/// the page goes away, the stream closes and the daemon releases its documents.
fn events(web: &Web, req: &Req, mut s: TcpStream) -> io::Result<()> {
    let Some(client) = client_id(req.query.get("client")) else { return reply(&mut s, 400, "text/plain", b"bad client", &[]) };
    let conn = daemon::connect()?;
    let mut w = conn.try_clone()?;
    writeln!(w, "{}", json!({"jsonrpc":"2.0","id":0,"method":"attach","params":{"client":client}}))?;
    w.flush()?;
    s.set_read_timeout(None)?;
    s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: keep-alive\r\n\r\nretry: 2000\n\n")?;
    s.flush()?;
    let (tx, rx) = mpsc::channel::<String>();
    let reader = conn.try_clone()?;
    thread::spawn(move || {
        for line in BufReader::new(reader).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let result = loop {
        match rx.recv_timeout(Duration::from_secs(15)) {
            Ok(line) => {
                // The attach reply (id 0) is not a notification.
                if line.contains("\"id\":0") && !line.contains("\"method\"") {
                    continue;
                }
                if let Err(e) = write!(s, "data: {line}\n\n").and_then(|_| s.flush()) {
                    break Err(e);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Err(e) = s.write_all(b": ping\n\n").and_then(|_| s.flush()) {
                    break Err(e);
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break Ok(()),
        }
    };
    let _ = conn.shutdown(std::net::Shutdown::Both);
    web.images.lock().unwrap_or_else(|e| e.into_inner()).remove(&client);
    result
}

fn image(web: &Web, req: &Req, s: &mut TcpStream) -> io::Result<()> {
    let (Some(client), Some(path)) = (client_id(req.query.get("client")), req.query.get("path")) else {
        return reply(s, 400, "text/plain", b"bad request", &[]);
    };
    let allowed = web.images.lock().unwrap_or_else(|e| e.into_inner()).get(&client).is_some_and(|set| set.contains(path));
    if !allowed {
        return reply(s, 403, "text/plain", b"not an image of an open document", &[]);
    }
    let ext = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let ctype = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => return reply(s, 415, "text/plain", b"not an image", &[]),
    };
    let bytes = match std::fs::metadata(path) {
        Ok(m) if m.is_file() && m.len() <= MAX_IMAGE => std::fs::read(path).ok(),
        _ => None,
    };
    let Some(bytes) = bytes else { return reply(s, 404, "text/plain", b"no such image", &[]) };
    reply(s, 200, ctype, &bytes, &[("Content-Security-Policy", "sandbox"), ("Cache-Control", "no-store")])
}

/// A link to a file that is not Markdown: VS Code at the line when asked and
/// installed, otherwise the file's default app (as Gloss.app does).
fn open_external(req: &Req, s: &mut TcpStream) -> io::Result<()> {
    let Ok(body) = serde_json::from_slice::<Value>(&req.body) else { return reply(s, 400, "text/plain", b"bad json", &[]) };
    let Some(path) = body.get("path").and_then(Value::as_str).filter(|p| p.starts_with('/')) else {
        return reply(s, 400, "text/plain", b"absolute path required", &[]);
    };
    if !Path::new(path).exists() {
        return json_reply(s, 404, &json!({"opened": false, "reason": "no such file"}));
    }
    if body.get("app").and_then(Value::as_str) == Some("gloss") {
        let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mac/Gloss.app");
        let ok = std::process::Command::new("/usr/bin/open").arg("-a").arg(&app).arg(path).status().map(|st| st.success()).unwrap_or(false);
        return json_reply(s, 200, &json!({"opened": ok}));
    }
    let line = body.get("line").and_then(Value::as_u64);
    let code = ["/usr/local/bin/code", "/opt/homebrew/bin/code", "/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code"]
        .into_iter()
        .find(|c| Path::new(c).exists());
    let status = match (line, code) {
        (Some(l), Some(c)) => std::process::Command::new(c).arg("-g").arg(format!("{path}:{l}")).status(),
        _ => std::process::Command::new("/usr/bin/open").arg(path).status(),
    };
    json_reply(s, 200, &json!({"opened": status.map(|st| st.success()).unwrap_or(false)}))
}

/// The Markdown files and folders in one folder, for the sidebar's file index.
/// Hidden entries are left out; at most 1,000 entries.
fn files(req: &Req, s: &mut TcpStream) -> io::Result<()> {
    let Some(dir) = req.query.get("dir").filter(|d| d.starts_with('/')) else {
        return reply(s, 400, "text/plain", b"absolute folder required", &[]);
    };
    let Ok(read) = std::fs::read_dir(dir) else { return json_reply(s, 404, &json!({"reason": "no such folder"})) };
    let mut entries: Vec<Value> = Vec::new();
    for e in read.flatten().take(5000) {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let Ok(meta) = e.metadata() else { continue };
        let kind = if meta.is_dir() {
            "dir"
        } else if is_markdown(&name) {
            "md"
        } else {
            continue;
        };
        let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0);
        entries.push(json!({"name": name, "path": e.path().to_string_lossy(), "kind": kind, "mtime": mtime, "size": meta.len()}));
        if entries.len() >= 1000 {
            break;
        }
    }
    entries.sort_by(|a, b| {
        (a["kind"] != "dir", a["name"].as_str().unwrap_or("").to_lowercase()).cmp(&(b["kind"] != "dir", b["name"].as_str().unwrap_or("").to_lowercase()))
    });
    let parent = Path::new(dir).parent().map(|p| p.to_string_lossy().into_owned());
    json_reply(s, 200, &json!({"dir": dir, "parent": parent, "entries": entries}))
}

fn is_markdown(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".md", ".markdown", ".mdown", ".mkd"].iter().any(|x| lower.ends_with(x))
}

/// Creates an empty Markdown document: never over an existing file, only in a
/// folder that exists, only with a Markdown name.
fn new_document(req: &Req, s: &mut TcpStream) -> io::Result<()> {
    let Ok(body) = serde_json::from_slice::<Value>(&req.body) else { return reply(s, 400, "text/plain", b"bad json", &[]) };
    let raw = body.get("path").and_then(Value::as_str).unwrap_or("");
    let path = match (raw.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => Path::new(&home).join(rest),
        _ => PathBuf::from(raw),
    };
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if !path.is_absolute() || !is_markdown(&name) || name.starts_with('.') {
        return json_reply(s, 400, &json!({"created": false, "reason": "give a full path ending in .md"}));
    }
    if !path.parent().is_some_and(Path::is_dir) {
        return json_reply(s, 404, &json!({"created": false, "reason": "that folder does not exist"}));
    }
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(_) => json_reply(s, 200, &json!({"created": true, "path": path.to_string_lossy()})),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => json_reply(s, 409, &json!({"created": false, "reason": "a file with that name already exists"})),
        Err(_) => json_reply(s, 500, &json!({"created": false, "reason": "the file could not be created"})),
    }
}

/// Shows a file in the Finder.
fn reveal(req: &Req, s: &mut TcpStream) -> io::Result<()> {
    let Ok(body) = serde_json::from_slice::<Value>(&req.body) else { return reply(s, 400, "text/plain", b"bad json", &[]) };
    let Some(path) = body.get("path").and_then(Value::as_str).filter(|p| p.starts_with('/') && Path::new(p).exists()) else {
        return reply(s, 400, "text/plain", b"no such file", &[]);
    };
    let ok = std::process::Command::new("/usr/bin/open").arg("-R").arg(path).status().map(|st| st.success()).unwrap_or(false);
    json_reply(s, 200, &json!({"opened": ok}))
}

fn static_file(web: &Web, s: &mut TcpStream, rel: &str, extra: &[(&str, &str)]) -> io::Result<()> {
    let ok = !rel.is_empty()
        && !rel.contains("..")
        && rel.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))
        && !rel.starts_with('/');
    if !ok {
        return reply(s, 404, "text/plain", b"not found", &[]);
    }
    let path = web.ui.join(rel);
    let Ok(bytes) = std::fs::read(&path) else { return reply(s, 404, "text/plain", b"not found", &[]) };
    let ctype = match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        "json" => "application/json",
        _ => "application/octet-stream",
    };
    let mut headers: Vec<(&str, &str)> = vec![("Content-Security-Policy", CSP), ("Cache-Control", "no-cache")];
    headers.extend_from_slice(extra);
    reply(s, 200, ctype, &bytes, &headers)
}

fn json_reply(s: &mut TcpStream, status: u16, v: &Value) -> io::Result<()> {
    reply(s, status, "application/json", v.to_string().as_bytes(), &[("Cache-Control", "no-store")])
}

fn reply(s: &mut TcpStream, status: u16, ctype: &str, body: &[u8], extra: &[(&str, &str)]) -> io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        415 => "Unsupported Media Type",
        421 => "Misdirected Request",
        502 => "Bad Gateway",
        _ => "Error",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes())?;
    s.write_all(body)?;
    s.flush()
}

fn read_req(r: &mut BufReader<TcpStream>) -> io::Result<Req> {
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "bad request");
    let mut line = String::new();
    r.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().ok_or_else(bad)?.to_string(), parts.next().ok_or_else(bad)?.to_string());
    let mut headers = HashMap::new();
    let mut size = line.len();
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 {
            return Err(bad());
        }
        size += h.len();
        if size > MAX_HEADER {
            return Err(bad());
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let len: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    if len > MAX_BODY {
        return Err(bad());
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    let (path, q) = target.split_once('?').unwrap_or((&target, ""));
    let query = q
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (unescape(k), unescape(v)))
        .collect();
    Ok(Req { method, path: unescape(path), query, headers, body })
}

fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn random_token() -> io::Result<String> {
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Recently opened paths (paths only, never text), for the documents strip.
fn recent_path() -> PathBuf {
    let base = std::env::var_os("GLOSS_SEEN_DIR")
        .map(|d| PathBuf::from(d).join(".."))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support/Gloss")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("web-recent.json")
}

fn fs_read_recent(p: &Path) -> Vec<String> {
    std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn remember(web: &Web, path: &str) {
    let mut list = web.recent.lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|p| p != path);
    list.insert(0, path.to_string());
    list.truncate(MAX_RECENT);
    if let Some(dir) = web.recent_file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = web.recent_file.with_extension("json.tmp");
    if std::fs::write(&tmp, serde_json::to_vec(&*list).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(&tmp, &web.recent_file);
    }
}
