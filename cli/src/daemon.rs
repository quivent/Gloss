//! `gloss daemon` (Unix socket, many clients) and `gloss serve --stdio`
//! (one client), plus the client side used by `gloss rpc` and
//! `gloss subscribe`.

use crate::hub::Hub;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub const IDLE_EXIT: Duration = Duration::from_secs(600);

pub fn socket_dir() -> PathBuf {
    let want = match std::env::var_os("GLOSS_SOCKET_DIR") {
        Some(d) => PathBuf::from(d),
        // Not $TMPDIR: macOS removes files there untouched for three days, and a daemon whose socket is gone holds
        // its lock unreachably (2026-12-09). Application Support is never cleaned.
        None => match std::env::var_os("HOME") {
            Some(home) => PathBuf::from(home).join("Library/Application Support/Gloss"),
            None => PathBuf::from(format!("/tmp/gloss-{}", uid())),
        },
    };
    // A Unix socket path must fit sun_path (104 bytes on macOS). A long
    // folder would make bind fail; use a short, stable folder in /tmp instead.
    if want.as_os_str().len() + "/gloss-00000000.sock".len() < 100 {
        return want;
    }
    let mut h: u64 = 0xcbf29ce484222325;
    for b in want.as_os_str().as_encoded_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    PathBuf::from(format!("/tmp/gloss-{}-{:08x}", uid(), h as u32))
}

fn uid() -> u32 {
    // SAFETY: getuid has no preconditions and cannot fail.
    unsafe { libc::getuid() }
}

/// The connecting process must run as this user (the folder is 0700 and the
/// socket 0600; this checks the peer itself).
fn same_user(conn: &UnixStream) -> bool {
    use std::os::fd::AsRawFd;
    let mut euid: libc::uid_t = 0;
    let mut egid: libc::gid_t = 0;
    // SAFETY: the fd is a live connected Unix socket owned by `conn`, and both
    // out-pointers point to valid locals.
    let rc = unsafe { libc::getpeereid(conn.as_raw_fd(), &mut euid, &mut egid) };
    rc == 0 && euid == uid()
}

/// The socket is named after this binary's identity (size and mtime), so a
/// rebuilt or upgraded `gloss` never talks to a daemon running an older
/// binary; the old one exits when idle.
pub fn build_tag() -> String {
    let meta = std::env::current_exe().and_then(fs::metadata).ok();
    let (len, mtime) = meta
        .map(|m| {
            let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
            (m.len(), t)
        })
        .unwrap_or((0, 0));
    let mut h: u64 = 0xcbf29ce484222325;
    for b in format!("{}|{len}|{mtime}", env!("CARGO_PKG_VERSION")).bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:08x}", h as u32)
}

pub fn socket_path() -> PathBuf {
    socket_dir().join(format!("gloss-{}.sock", build_tag()))
}

fn ensure_dir() -> io::Result<PathBuf> {
    let d = socket_dir();
    fs::create_dir_all(&d)?;
    fs::set_permissions(&d, fs::Permissions::from_mode(0o700))?;
    Ok(d)
}

/// Runs the daemon in the foreground until idle.
pub fn run_daemon() -> io::Result<()> {
    let d = ensure_dir()?;
    let lock = fs::OpenOptions::new().create(true).write(true).truncate(false).open(d.join(format!("gloss-{}.lock", build_tag())))?;
    if lock.try_lock().is_err() {
        // Another daemon is running. One that cannot be reached (its socket gone) is said, not passed over in silence;
        // it exits on its own next sweep, and the next client starts this one again.
        if !socket_path().exists() {
            eprintln!("gloss daemon: another daemon holds the lock but its socket {} is gone", socket_path().display());
        }
        return Ok(());
    }
    let sock = socket_path();
    let _ = fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock)?;
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o600))?;
    let bound = fs::metadata(&sock).map(|m| std::os::unix::fs::MetadataExt::ino(&m)).ok();
    let hub = Hub::new();
    {
        let hub = hub.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_secs(5));
            hub.sweep();
            // A daemon whose socket no longer leads to it cannot be reached: it exits, releasing the lock.
            if fs::metadata(socket_path()).map(|m| std::os::unix::fs::MetadataExt::ino(&m)).ok() != bound {
                eprintln!("gloss daemon: socket {} is gone; exiting so the next client starts a reachable daemon", socket_path().display());
                std::process::exit(0);
            }
            let idle = crate::hub::lock(&hub.last_activity).elapsed();
            if hub.attached() == 0 && crate::hub::lock(&hub.server).is_idle() && idle >= IDLE_EXIT {
                let _ = fs::remove_file(socket_path());
                std::process::exit(0);
            }
        });
    }
    for conn in listener.incoming() {
        let Ok(conn) = conn else { continue };
        if !same_user(&conn) {
            continue;
        }
        let hub = hub.clone();
        thread::spawn(move || {
            let _ = serve_conn(hub, conn);
        });
    }
    drop(lock);
    Ok(())
}


fn serve_conn(hub: Arc<Hub>, conn: UnixStream) -> io::Result<()> {
    let reader = BufReader::new(conn.try_clone()?);
    let (tx, rx) = mpsc::channel::<String>();
    let mut out = conn.try_clone()?;
    let writer = thread::spawn(move || {
        for line in rx {
            if out.write_all(line.as_bytes()).is_err() || out.write_all(b"\n").is_err() {
                break;
            }
            let _ = out.flush();
        }
    });
    let mut attached: Option<(String, u64)> = None;
    let mut client = String::new();
    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        // `attach` makes this connection the client's notification stream.
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
            if v.get("method").and_then(|m| m.as_str()) == Some("attach") {
                client = v["params"]["client"].as_str().unwrap_or("").to_string();
                let id = hub.attach(&client, tx.clone());
                attached = Some((client.clone(), id));
                if let Some(rid) = v.get("id") {
                    let _ = tx.send(serde_json::json!({"jsonrpc":"2.0","id":rid,"result":true}).to_string());
                }
                continue;
            }
        }
        if let Some(resp) = hub.request(&line, &client) {
            let _ = tx.send(resp);
        }
    }
    if let Some((c, id)) = attached {
        hub.detach(&c, id);
    }
    drop(tx);
    let _ = writer.join();
    Ok(())
}

/// `gloss serve --stdio`: one client on stdin/stdout, with notifications.
pub fn run_stdio() -> io::Result<()> {
    let hub = Hub::new();
    let (tx, rx) = mpsc::channel::<String>();
    hub.attach("stdio", tx.clone());
    let writer = thread::spawn(move || {
        let stdout = io::stdout();
        for line in rx {
            let mut o = stdout.lock();
            if writeln!(o, "{line}").is_err() {
                break;
            }
            let _ = o.flush();
        }
    });
    for line in io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(resp) = hub.request(&line, "stdio") {
            let _ = tx.send(resp);
        }
    }
    drop(tx);
    hub.detach("stdio", 1);
    let _ = writer;
    Ok(())
}

/// Connects to the daemon, starting it when needed.
pub fn connect() -> io::Result<UnixStream> {
    if let Ok(s) = UnixStream::connect(socket_path()) {
        return Ok(s);
    }
    ensure_dir()?;
    let exe = std::env::current_exe()?;
    let log = fs::OpenOptions::new().create(true).append(true).open(socket_dir().join("daemon.log"))?;
    {
        use std::os::unix::process::CommandExt;
        std::process::Command::new(exe)
            .arg("daemon")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(log)
            .process_group(0)
            .spawn()?;
    }
    let until = Instant::now() + Duration::from_millis(1500);
    loop {
        if let Ok(s) = UnixStream::connect(socket_path()) {
            return Ok(s);
        }
        if Instant::now() > until {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "gloss daemon did not start"));
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// One request through the daemon; returns the response object.
pub fn rpc(method: &str, params: serde_json::Value, client: &str) -> io::Result<serde_json::Value> {
    let conn = connect()?;
    let mut w = conn.try_clone()?;
    let req = serde_json::json!({"jsonrpc":"2.0","id":1,"method":method,"params":params,"client":client});
    writeln!(w, "{req}")?;
    w.flush()?;
    let mut r = BufReader::new(conn);
    let mut line = String::new();
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "daemon closed the connection"));
        }
        let v: serde_json::Value = serde_json::from_str(line.trim()).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if v.get("id") == Some(&serde_json::json!(1)) {
            return Ok(v);
        }
    }
}

/// `gloss subscribe --client X`: prints the client's notifications, one
/// per line, until the daemon goes away or stdout closes.
pub fn subscribe(client: &str) -> io::Result<()> {
    let conn = connect()?;
    let mut w = conn.try_clone()?;
    writeln!(w, "{}", serde_json::json!({"jsonrpc":"2.0","id":0,"method":"attach","params":{"client":client}}))?;
    w.flush()?;
    let stdout = io::stdout();
    for line in BufReader::new(conn).lines() {
        let line = line?;
        let mut o = stdout.lock();
        writeln!(o, "{line}")?;
        o.flush()?;
    }
    Ok(())
}
