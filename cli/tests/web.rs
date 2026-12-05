//! `gloss web` (decision 0012): a real bridge on a free port and a private
//! daemon socket. Checks the security rules and the paths the Vision page uses.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_gloss");

struct Web {
    child: Child,
    daemon: Child,
    port: u16,
    dir: PathBuf,
}

impl Drop for Web {
    fn drop(&mut self) {
        for c in [&mut self.child, &mut self.daemon] {
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn start(name: &str) -> Web {
    let base = std::env::var_os("GLOSS_TEST_TMP").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = base.join(format!("gloss-web-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("docs")).unwrap();
    std::fs::create_dir_all(dir.join("ui")).unwrap();
    std::fs::write(dir.join("ui/index.html"), "<!doctype html><title>t</title>").unwrap();
    // Our own daemon on a private socket, so nothing outlives the test.
    let daemon = Command::new(BIN)
        .arg("daemon")
        .env("GLOSS_SOCKET_DIR", dir.join("sock"))
        .env("GLOSS_SEEN_DIR", dir.join("seen"))
        .spawn()
        .unwrap();
    for _ in 0..200 {
        let ready = std::fs::read_dir(dir.join("sock")).map(|d| d.flatten().any(|e| e.path().extension().is_some_and(|x| x == "sock"))).unwrap_or(false);
        if ready {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut child = Command::new(BIN)
        .args(["web", "--port", "0", "--ui"])
        .arg(dir.join("ui"))
        .env("GLOSS_SOCKET_DIR", dir.join("sock"))
        .env("GLOSS_SEEN_DIR", dir.join("seen"))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let port = line.trim().trim_end_matches('/').rsplit(':').next().unwrap().parse().unwrap();
    Web { child, daemon, port, dir }
}

struct Reply {
    status: u16,
    headers: String,
    body: String,
}

fn request(port: u16, raw: &str) -> Reply {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(raw.as_bytes()).unwrap();
    let mut bytes = Vec::new();
    s.read_to_end(&mut bytes).unwrap();
    let out = String::from_utf8_lossy(&bytes).into_owned();
    let (head, body) = out.split_once("\r\n\r\n").unwrap_or((&out, ""));
    let status = head.get(9..12).and_then(|s| s.parse().ok()).unwrap_or_else(|| panic!("no HTTP reply to {:?}: {out:?}", raw.lines().next()));
    Reply { status, headers: head.to_string(), body: body.to_string() }
}

fn get(w: &Web, path: &str, host: &str, cookie: Option<&str>) -> Reply {
    let c = cookie.map(|c| format!("Cookie: gloss_session={c}\r\n")).unwrap_or_default();
    request(w.port, &format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n{c}Connection: close\r\n\r\n"))
}

fn post(w: &Web, path: &str, body: &str, cookie: Option<&str>, origin: Option<&str>) -> Reply {
    let c = cookie.map(|c| format!("Cookie: gloss_session={c}\r\n")).unwrap_or_default();
    let o = origin.map(|o| format!("Origin: {o}\r\n")).unwrap_or_default();
    request(
        w.port,
        &format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{c}{o}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            w.port,
            body.len()
        ),
    )
}

fn session(w: &Web) -> String {
    let r = get(w, "/", &format!("127.0.0.1:{}", w.port), None);
    assert_eq!(r.status, 200);
    let line = r.headers.lines().find(|l| l.to_ascii_lowercase().starts_with("set-cookie:")).expect("a session cookie");
    assert!(line.contains("HttpOnly") && line.contains("SameSite=Strict"), "{line}");
    line.split("gloss_session=").nth(1).unwrap().split(';').next().unwrap().to_string()
}

#[test]
fn refuses_other_hosts_missing_cookies_and_foreign_origins() {
    let w = start("security");
    let host = format!("127.0.0.1:{}", w.port);
    let origin = format!("http://127.0.0.1:{}", w.port);
    // DNS rebinding: a request naming another host is refused, even for the page.
    assert_eq!(get(&w, "/", "evil.example:80", None).status, 421);
    assert_eq!(get(&w, "/_vision/health", &format!("attacker.test:{}", w.port), None).status, 421);
    // The health check Vision's toolkit uses needs no session.
    let h = get(&w, "/_vision/health", &host, None);
    assert_eq!((h.status, h.body.as_str()), (200, r#"{"id":"gloss","name":"Gloss"}"#));
    let page = get(&w, "/", &host, None);
    assert!(page.headers.contains("Content-Security-Policy: default-src 'self'"), "{}", page.headers);
    let cookie = session(&w);
    let hello = r#"{"client":"testclient01","method":"hello","params":{}}"#;
    assert_eq!(post(&w, "/api/rpc", hello, None, Some(&origin)).status, 403, "no cookie");
    assert_eq!(post(&w, "/api/rpc", hello, Some("0000"), Some(&origin)).status, 403, "wrong cookie");
    assert_eq!(post(&w, "/api/rpc", hello, Some(&cookie), None).status, 403, "no origin");
    assert_eq!(post(&w, "/api/rpc", hello, Some(&cookie), Some("http://evil.example")).status, 403, "foreign origin");
    let ok = post(&w, "/api/rpc", hello, Some(&cookie), Some(&origin));
    assert_eq!(ok.status, 200, "{}", ok.body);
    assert!(ok.body.contains("\"protocol\":1"), "{}", ok.body);
    // Only the allowlisted methods reach the daemon.
    let stats = post(&w, "/api/rpc", r#"{"client":"testclient01","method":"stats","params":{}}"#, Some(&cookie), Some(&origin));
    assert_eq!(stats.status, 400);
    let bad_client = post(&w, "/api/rpc", r#"{"client":"x","method":"hello","params":{}}"#, Some(&cookie), Some(&origin));
    assert_eq!(bad_client.status, 400);
    // Static files cannot climb out of the UI folder.
    assert_eq!(get(&w, "/../Cargo.toml", &host, None).status, 404);
    assert_eq!(get(&w, "/%2e%2e/Cargo.toml", &host, None).status, 404);
}

#[test]
fn serves_only_images_the_core_listed_for_this_client() {
    let w = start("images");
    let origin = format!("http://127.0.0.1:{}", w.port);
    let cookie = session(&w);
    let docs = w.dir.join("docs");
    // A 1×1 PNG.
    let png: [u8; 67] = [
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f,
        0x15, 0xc4, 0x89, 0, 0, 0, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0, 1, 0, 0, 5, 0, 1, 0x0d, 0x0a, 0x2d, 0xb4, 0, 0, 0, 0,
        0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];
    std::fs::write(docs.join("pic.png"), png).unwrap();
    std::fs::write(docs.join("secret.png"), png).unwrap();
    std::fs::write(docs.join("doc.md"), "# Pictures\n\n![a pixel](pic.png)\n").unwrap();
    let pic = docs.join("pic.png").canonicalize().unwrap();
    let secret = docs.join("secret.png").canonicalize().unwrap();
    let img = |client: &str, p: &PathBuf| {
        let q: String = p.to_str().unwrap().bytes().map(|b| if b.is_ascii_alphanumeric() || b"/._-".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
        get(&w, &format!("/api/img?client={client}&path={q}"), &format!("127.0.0.1:{}", w.port), Some(&cookie)).status
    };
    // Before any window, nothing is served.
    assert_eq!(img("imageclient01", &pic), 403);
    let open = post(
        &w,
        "/api/rpc",
        &format!(r#"{{"client":"imageclient01","method":"open","params":{{"path":"{}"}}}}"#, docs.join("doc.md").display()),
        Some(&cookie),
        Some(&origin),
    );
    let doc = open.body.split("\"doc\":").nth(1).unwrap().split(|c: char| !c.is_ascii_digit()).next().unwrap().to_string();
    let window = post(
        &w,
        "/api/rpc",
        &format!(r#"{{"client":"imageclient01","method":"window","params":{{"doc":{doc},"anchor":"top","ops":true,"markdown":false}}}}"#),
        Some(&cookie),
        Some(&origin),
    );
    assert_eq!(window.status, 200, "{}", window.body);
    assert_eq!(img("imageclient01", &pic), 200, "the image the window listed");
    assert_eq!(img("imageclient01", &secret), 403, "a file no window listed");
    assert_eq!(img("otherclient01", &pic), 403, "another client's image");
}

#[test]
fn streams_changes_as_server_sent_events() {
    let w = start("events");
    let origin = format!("http://127.0.0.1:{}", w.port);
    let cookie = session(&w);
    let path = w.dir.join("docs/live.md");
    std::fs::write(&path, "# Live\n\nfirst\n").unwrap();
    let mut s = TcpStream::connect(("127.0.0.1", w.port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(s, "GET /api/events?client=eventclient01 HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: gloss_session={cookie}\r\n\r\n", w.port).unwrap();
    let mut r = BufReader::new(s);
    let mut line = String::new();
    r.read_line(&mut line).unwrap();
    assert!(line.starts_with("HTTP/1.1 200"), "{line}");
    let open = post(
        &w,
        "/api/rpc",
        &format!(r#"{{"client":"eventclient01","method":"open","params":{{"path":"{}"}}}}"#, path.display()),
        Some(&cookie),
        Some(&origin),
    );
    let doc = open.body.split("\"doc\":").nth(1).unwrap().split(|c: char| !c.is_ascii_digit()).next().unwrap().to_string();
    post(&w, "/api/rpc", &format!(r#"{{"client":"eventclient01","method":"subscribe","params":{{"doc":{doc}}}}}"#), Some(&cookie), Some(&origin));
    std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"\n## Added\n\nsecond\n").unwrap();
    let mut seen = false;
    for _ in 0..40 {
        line.clear();
        if r.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        if line.starts_with("data: ") && line.contains("\"method\":\"changed\"") {
            assert!(line.contains(&format!("\"doc\":{doc}")), "{line}");
            seen = true;
            break;
        }
    }
    assert!(seen, "a changed notification arrived as an SSE data line");
}

#[test]
fn edits_through_the_bridge_and_creates_documents_safely() {
    let w = start("edit");
    let origin = format!("http://127.0.0.1:{}", w.port);
    let cookie = session(&w);
    let docs = w.dir.join("docs");
    let path = docs.join("new.md");
    // Create: a new Markdown file, never over an existing one, never outside a folder that exists.
    let body = |p: &std::path::Path| format!(r#"{{"path":"{}"}}"#, p.display());
    let made = post(&w, "/api/new", &body(&path), Some(&cookie), Some(&origin));
    assert_eq!(made.status, 200, "{}", made.body);
    assert_eq!(post(&w, "/api/new", &body(&path), Some(&cookie), Some(&origin)).status, 409);
    assert_eq!(post(&w, "/api/new", &body(&docs.join("no/such/x.md")), Some(&cookie), Some(&origin)).status, 404);
    assert_eq!(post(&w, "/api/new", &body(&docs.join("x.txt")), Some(&cookie), Some(&origin)).status, 400);
    assert_eq!(post(&w, "/api/new", &body(&docs.join("y.md")), None, Some(&origin)).status, 403, "a session is required");
    // Edit: insert at the top of the empty document, then replace that block.
    let open = post(&w, "/api/rpc", &format!(r#"{{"client":"editclient01","method":"open","params":{{"path":"{}"}}}}"#, path.display()), Some(&cookie), Some(&origin));
    let doc = open.body.split("\"doc\":").nth(1).unwrap().split(|c: char| !c.is_ascii_digit()).next().unwrap().to_string();
    let version = |b: &str| b.split("\"version\":").nth(1).unwrap().split(|c: char| !c.is_ascii_digit()).next().unwrap().to_string();
    let v = version(&open.body);
    let ins = post(&w, "/api/rpc", &format!(r##"{{"client":"editclient01","method":"edit","params":{{"doc":{doc},"after":"top","text":"# Hello","expect_version":{v}}}}}"##), Some(&cookie), Some(&origin));
    assert_eq!(ins.status, 200, "{}", ins.body);
    assert!(ins.body.contains("\"result\""), "{}", ins.body);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "# Hello\n");
    let stale = post(&w, "/api/rpc", &format!(r#"{{"client":"editclient01","method":"edit","params":{{"doc":{doc},"after":"top","text":"x","expect_version":{v}}}}}"#), Some(&cookie), Some(&origin));
    assert!(stale.body.contains("-32002"), "a stale version is refused: {}", stale.body);
}
