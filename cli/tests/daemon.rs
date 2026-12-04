//! The daemon end to end (audit 2026-12-04): a real `lectern daemon` on a
//! private socket, a subscribed client, file changes, seen marks written by
//! another process, and the input that used to crash it.

use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc;
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_lectern");

struct Daemon {
    child: Child,
    dir: PathBuf,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn start(name: &str) -> Daemon {
    let base = std::env::var_os("LECTERN_TEST_TMP").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = base.join(format!("lectern-daemon-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("docs")).unwrap();
    let child = Command::new(BIN)
        .arg("daemon")
        .env("LECTERN_SOCKET_DIR", dir.join("sock"))
        .env("LECTERN_SEEN_DIR", dir.join("seen"))
        .spawn()
        .unwrap();
    for _ in 0..100 {
        if sock(&dir).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Daemon { child, dir }
}

/// Where the daemon put its socket (a short /tmp folder when the test folder's
/// path would not fit a socket address): ask the binary itself.
fn sock(dir: &Path) -> Option<PathBuf> {
    let out = Command::new(BIN).args(["socket-path"]).env("LECTERN_SOCKET_DIR", dir.join("sock")).output().ok()?;
    let p = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    p.exists().then_some(p)
}

fn rpc(d: &Daemon, method: &str, params: Value) -> Value {
    let out = Command::new(BIN)
        .args(["rpc", "--client", "t", method, &params.to_string()])
        .env("LECTERN_SOCKET_DIR", d.dir.join("sock"))
        .env("LECTERN_SEEN_DIR", d.dir.join("seen"))
        .output()
        .unwrap();
    if out.status.success() {
        serde_json::from_slice(&out.stdout).unwrap()
    } else {
        serde_json::json!({ "error": String::from_utf8_lossy(&out.stderr) })
    }
}

/// Attaches as client `t` and forwards every line it receives.
fn listen(d: &Daemon) -> mpsc::Receiver<Value> {
    let mut s = UnixStream::connect(sock(&d.dir).unwrap()).unwrap();
    writeln!(s, r#"{{"jsonrpc":"2.0","id":0,"method":"attach","params":{{"client":"t"}}}}"#).unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(s).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                let _ = tx.send(v);
            }
        }
    });
    rx
}

fn wait_for(rx: &mpsc::Receiver<Value>, method: &str) -> Option<Value> {
    let until = std::time::Instant::now() + Duration::from_secs(3);
    while let Some(left) = until.checked_duration_since(std::time::Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(v) if v["method"] == method => return Some(v),
            Ok(_) => continue,
            Err(_) => return None,
        }
    }
    None
}

#[test]
fn live_changes_seen_sync_and_hostile_links() {
    let d = start("live");
    let doc = d.dir.join("docs/plan.md");
    std::fs::write(&doc, "# Plan\n\n- [ ] one\n\nSee [the report](informe-100%añ.md) and ![c](img/%e2%9c%93.png).\n").unwrap();
    let rx = listen(&d);
    std::thread::sleep(Duration::from_millis(100));
    let open = rpc(&d, "open", serde_json::json!({ "path": doc }));
    let n = open["doc"].as_u64().expect("open");
    assert_eq!(rpc(&d, "subscribe", serde_json::json!({ "doc": n })), Value::Bool(true));

    // The link that used to panic the daemon is served normally.
    let w = rpc(&d, "window", serde_json::json!({ "doc": n, "file_links": true, "ops": true }));
    assert!(w["markdown"].as_str().unwrap().contains("file://"), "{w}");
    assert!(rpc(&d, "progress", serde_json::json!({ "doc": n }))["total"] == 1, "still serving");

    // An agent appends: the subscriber hears it.
    let mut text = std::fs::read_to_string(&doc).unwrap();
    text.push_str("\nAppended by an agent.\n");
    std::fs::write(&doc, &text).unwrap();
    let cs = wait_for(&rx, "changed").expect("changed notification");
    assert_eq!(cs["params"]["unseen"], 1);

    // Another process (Lectern.app) marks it seen: the daemon picks it up live.
    std::env::set_var("LECTERN_SEEN_DIR", d.dir.join("seen"));
    let mut other = lectern_core::Doc::open(&doc).unwrap();
    other.mark_seen(None);
    let seen = wait_for(&rx, "seen").expect("seen notification");
    assert_eq!(seen["params"]["unseen"], 0);
    let w = rpc(&d, "window", serde_json::json!({ "doc": n, "markdown": false }));
    assert!(w["blocks"].as_array().unwrap().iter().all(|b| b.get("changed").is_none()), "{w}");
}
