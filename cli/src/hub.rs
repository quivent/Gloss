//! The shared state behind `lectern daemon` and `lectern serve --stdio`:
//! the RPC server, the clients' notification sinks and the file watcher.

use lectern_core::rpc::{Notice, Server};
use notify::{RecursiveMode, Watcher};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

pub type Sink = Sender<String>;

/// Locks without inheriting a poisoned state: the server catches panics per
/// request, and the daemon must keep serving even if a thread died holding a lock.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Hub {
    pub server: Mutex<Server>,
    sinks: Mutex<HashMap<String, Vec<(u64, Sink)>>>,
    watched: Mutex<HashSet<PathBuf>>,
    watcher: Mutex<Option<notify::RecommendedWatcher>>,
    pub last_activity: Mutex<Instant>,
    next_sink: Mutex<u64>,
}

impl Hub {
    pub fn new() -> Arc<Hub> {
        let hub = Arc::new(Hub {
            server: Mutex::new(Server::default()),
            sinks: Mutex::new(HashMap::new()),
            watched: Mutex::new(HashSet::new()),
            watcher: Mutex::new(None),
            last_activity: Mutex::new(Instant::now()),
            next_sink: Mutex::new(1),
        });
        let (tx, rx) = mpsc::channel::<PathBuf>();
        let w = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(ev) = res {
                for p in ev.paths {
                    let dir = if p.is_dir() { p.clone() } else { p.parent().map(|x| x.to_path_buf()).unwrap_or(p.clone()) };
                    let _ = tx.send(dir);
                }
            }
        })
        .ok();
        *lock(&hub.watcher) = w;
        let h2 = hub.clone();
        thread::spawn(move || debounce_loop(h2, rx));
        hub
    }

    /// Handles a request line from `client`; returns the response line.
    pub fn request(&self, line: &str, default_client: &str) -> Option<String> {
        *lock(&self.last_activity) = Instant::now();
        let v: Option<serde_json::Value> = serde_json::from_str(line).ok();
        let client = v
            .as_ref()
            .and_then(|v| v.get("client"))
            .and_then(|c| c.as_str())
            .unwrap_or(default_client)
            .to_string();
        let (resp, notices) = {
            let mut s = lock(&self.server);
            s.handle_line(line, &client)
        };
        self.deliver(notices);
        self.sync_watches();
        resp
    }

    pub fn attach(&self, client: &str, sink: Sink) -> u64 {
        let mut n = lock(&self.next_sink);
        let id = *n;
        *n += 1;
        lock(&self.sinks).entry(client.to_string()).or_default().push((id, sink));
        id
    }

    /// A sink went away; when it was the client's last, release what it held.
    pub fn detach(&self, client: &str, id: u64) {
        let last = {
            let mut sinks = lock(&self.sinks);
            if let Some(v) = sinks.get_mut(client) {
                v.retain(|(i, _)| *i != id);
                if v.is_empty() {
                    sinks.remove(client);
                    true
                } else {
                    false
                }
            } else {
                true
            }
        };
        if last {
            lock(&self.server).release_client(client);
            self.sync_watches();
        }
    }

    pub fn attached(&self) -> usize {
        lock(&self.sinks).len()
    }

    pub fn deliver(&self, notices: Vec<Notice>) {
        if notices.is_empty() {
            return;
        }
        let sinks = lock(&self.sinks);
        for n in notices {
            for c in &n.clients {
                if let Some(v) = sinks.get(c) {
                    for (_, s) in v {
                        let _ = s.send(n.line.clone());
                    }
                }
            }
        }
    }

    /// Watches exactly the folders of the open documents, plus the seen
    /// store (marks written by Lectern.app reach the pane live).
    pub fn sync_watches(&self) {
        let mut want = lock(&self.server).watched_dirs();
        if !want.is_empty() {
            let sd = lectern_core::seen::dir();
            let _ = std::fs::create_dir_all(&sd);
            want.insert(std::fs::canonicalize(&sd).unwrap_or(sd));
        }
        let mut have = lock(&self.watched);
        let mut w = lock(&self.watcher);
        let Some(w) = w.as_mut() else { return };
        for d in have.difference(&want).cloned().collect::<Vec<_>>() {
            let _ = w.unwatch(&d);
            have.remove(&d);
        }
        for d in want.difference(&have.clone()).cloned().collect::<Vec<_>>() {
            if w.watch(&d, RecursiveMode::NonRecursive).is_ok() {
                have.insert(d);
            }
        }
    }

    /// Closes documents nobody uses any more.
    pub fn sweep(&self) {
        let attached: HashSet<String> = lock(&self.sinks).keys().cloned().collect();
        let closed = lock(&self.server).sweep(Duration::from_secs(30), Duration::from_secs(600), &attached);
        if closed > 0 {
            self.sync_watches();
        }
    }
}

/// Collects watcher events for 30 ms, then refreshes the documents in the
/// folders that changed and delivers the change sets.
fn debounce_loop(hub: Arc<Hub>, rx: Receiver<PathBuf>) {
    while let Ok(first) = rx.recv() {
        let mut dirs = HashSet::new();
        dirs.insert(first);
        let until = Instant::now() + Duration::from_millis(30);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match rx.recv_timeout(left) {
                Ok(d) => {
                    dirs.insert(d);
                }
                Err(_) => break,
            }
        }
        let notices = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut s = lock(&hub.server);
            let mut all = Vec::new();
            let seen_dir = std::fs::canonicalize(lectern_core::seen::dir()).ok();
            for d in &dirs {
                let canon = std::fs::canonicalize(d).unwrap_or(d.clone());
                if Some(&canon) == seen_dir.as_ref() {
                    all.extend(s.sync_seen_all());
                } else {
                    all.extend(s.refresh_dir(Some(&canon)));
                }
            }
            all
        }))
        .unwrap_or_default();
        hub.deliver(notices);
    }
}
