//! JSON-RPC 2.0 server state (protocol 1). Transport-free: the CLI feeds it
//! lines from stdio or the daemon socket and routes the notifications it
//! returns to the clients named on them.

use crate::api::{self, WindowArgs};
use crate::doc::{parse_id, Anchor, Doc, OpenOptions};
use crate::error::{Error, Result};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const ANON: &str = "";

struct Entry {
    doc: Doc,
    holders: HashSet<String>,
    subs: HashSet<String>,
    last_used: Instant,
}

/// A notification and the clients it is for.
pub struct Notice {
    pub clients: Vec<String>,
    pub line: String,
}

pub struct Server {
    docs: HashMap<u32, Entry>,
    by_path: HashMap<PathBuf, u32>,
    next: u32,
    opts: OpenOptions,
}

impl Default for Server {
    fn default() -> Self {
        Server::new(OpenOptions::default())
    }
}

fn p_str<'a>(p: &'a Value, k: &str) -> Option<&'a str> {
    p.get(k).and_then(|v| v.as_str())
}
fn p_u64(p: &Value, k: &str) -> Option<u64> {
    p.get(k).and_then(|v| v.as_u64())
}

impl Server {
    pub fn new(opts: OpenOptions) -> Server {
        Server { docs: HashMap::new(), by_path: HashMap::new(), next: 1, opts }
    }

    pub fn doc_count(&self) -> usize {
        self.docs.len()
    }

    /// Folders holding open documents (for the file watcher).
    pub fn watched_dirs(&self) -> HashSet<PathBuf> {
        self.docs.values().filter_map(|e| e.doc.real_path().parent().map(|p| p.to_path_buf())).collect()
    }

    /// Handles one request line; returns the response line, if any.
    pub fn handle_line(&mut self, line: &str, client: &str) -> (Option<String>, Vec<Notice>) {
        let req: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                let r = json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":format!("parse error: {e}")}});
                return (Some(r.to_string()), Vec::new());
            }
        };
        let (resp, notices) = self.handle(&req, client);
        (resp.map(|v| v.to_string()), notices)
    }

    pub fn handle(&mut self, req: &Value, client: &str) -> (Option<Value>, Vec<Notice>) {
        let id = req.get("id").cloned();
        let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(json!({}));
        let mut notices = Vec::new();
        // A bug in one request must not take the server down: a panic becomes
        // this request's error and the next request is served normally.
        let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.call(method, &params, client, &mut notices))) {
            Ok(r) => r,
            Err(p) => {
                let what = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                Err(Error::Internal(what))
            }
        };
        let resp = id.map(|id| match result {
            Ok(v) => json!({"jsonrpc":"2.0","id":id,"result":v}),
            Err(e) => json!({"jsonrpc":"2.0","id":id,"error":{"code":e.code(),"message":e.to_string(),"data":{"name":e.name()}}}),
        });
        (resp, notices)
    }

    fn resolve_doc(&mut self, p: &Value, client: &str, notices: &mut Vec<Notice>) -> Result<u32> {
        if let Some(n) = p_u64(p, "doc") {
            let n = n as u32;
            return if self.docs.contains_key(&n) { Ok(n) } else { Err(Error::Protocol(format!("doc {n} is not open"))) };
        }
        if let Some(path) = p_str(p, "path") {
            return self.open_path_notify(Path::new(path), client, notices);
        }
        Err(Error::Protocol("doc or path required".into()))
    }

    pub fn open_path(&mut self, path: &Path, client: &str) -> Result<u32> {
        let mut notices = Vec::new();
        self.open_path_notify(path, client, &mut notices)
    }

    /// Opens (or re-uses) a document. Re-using refreshes it, and the change
    /// set goes to subscribers like any other: it must not be swallowed.
    pub fn open_path_notify(&mut self, path: &Path, client: &str, notices: &mut Vec<Notice>) -> Result<u32> {
        let abs = if path.is_absolute() { path.to_path_buf() } else { std::env::current_dir()?.join(path) };
        let real = std::fs::canonicalize(&abs).map_err(Error::from_open)?;
        if let Some(&n) = self.by_path.get(&real) {
            let e = self.docs.get_mut(&n).unwrap();
            e.holders.insert(client.to_string());
            e.last_used = Instant::now();
            let _ = self.refresh_doc(n, notices);
            return Ok(n);
        }
        let doc = Doc::open_with(&abs, self.opts)?;
        let n = self.next;
        self.next += 1;
        self.by_path.insert(real, n);
        let mut holders = HashSet::new();
        holders.insert(client.to_string());
        self.docs.insert(n, Entry { doc, holders, subs: HashSet::new(), last_used: Instant::now() });
        Ok(n)
    }

    fn entry(&mut self, n: u32) -> Result<&mut Entry> {
        let e = self.docs.get_mut(&n).ok_or_else(|| Error::Protocol(format!("doc {n} is not open")))?;
        e.last_used = Instant::now();
        Ok(e)
    }

    fn call(&mut self, method: &str, p: &Value, client: &str, notices: &mut Vec<Notice>) -> Result<Value> {
        match method {
            "hello" => Ok(json!({
                "protocol": api::PROTOCOL,
                "version": env!("CARGO_PKG_VERSION"),
                "features": api::FEATURES,
            })),
            "open" => {
                let n = self.resolve_doc(p, client, notices)?;
                Ok(api::summary(n, &self.entry(n)?.doc))
            }
            "window" => {
                let n = self.resolve_doc(p, client, notices)?;
                let mut a = WindowArgs::default();
                if let Some(s) = p_str(p, "anchor") {
                    a.anchor = Anchor::parse(s)?;
                }
                if let Some(v) = p_u64(p, "before") {
                    a.before = v as usize;
                }
                if let Some(v) = p_u64(p, "after") {
                    a.after = v as usize;
                }
                if let Some(v) = p_u64(p, "max_bytes") {
                    a.max_bytes = (v as usize).clamp(256, 8 << 20);
                }
                a.ops = p.get("ops").and_then(|v| v.as_bool()).unwrap_or(false);
                a.skip_front_matter = p.get("front_matter").and_then(|v| v.as_bool()) == Some(false);
                a.no_text = p.get("markdown").and_then(|v| v.as_bool()) == Some(false);
                a.file_links = p.get("file_links").and_then(|v| v.as_bool()).unwrap_or(false);
                a.fold = p.get("fold").and_then(|v| v.as_array()).map(|x| x.iter().filter_map(|s| s.as_str().and_then(parse_id)).collect()).unwrap_or_default();
                let e = self.entry(n)?;
                e.doc.sync_seen();
                let mut w = api::window(&e.doc, &a)?;
                w["doc"] = json!(n);
                Ok(w)
            }
            "outline" => {
                let n = self.resolve_doc(p, client, notices)?;
                let depth = p_u64(p, "depth").unwrap_or(6).min(6) as u8;
                Ok(api::outline(&self.entry(n)?.doc, depth))
            }
            "progress" => {
                let n = self.resolve_doc(p, client, notices)?;
                Ok(api::progress(&self.entry(n)?.doc))
            }
            "search" => {
                let n = self.resolve_doc(p, client, notices)?;
                let q = p_str(p, "query").ok_or_else(|| Error::Protocol("query required".into()))?;
                let limit = p_u64(p, "limit").unwrap_or(100).min(10_000) as usize;
                let from = p_u64(p, "cont").unwrap_or(0) as usize;
                Ok(api::search(&self.entry(n)?.doc, q, limit, from))
            }
            "tasks" => {
                let n = self.resolve_doc(p, client, notices)?;
                Ok(api::tasks(&self.entry(n)?.doc))
            }
            "block" => {
                let n = self.resolve_doc(p, client, notices)?;
                let id = p_str(p, "block").and_then(parse_id).ok_or(Error::BadAnchor)?;
                let d = &self.entry(n)?.doc;
                let i = d.find(id).ok_or(Error::BadAnchor)?;
                let b = d.blocks()[i];
                Ok(json!({ "id": crate::doc::id_str(id), "text": String::from_utf8_lossy(d.block_bytes(&b)) }))
            }
            "refresh" => {
                let n = self.resolve_doc(p, client, notices)?;
                Ok(self.refresh_doc(n, notices)?.unwrap_or(Value::Null))
            }
            "toggle_task" => {
                let n = self.resolve_doc(p, client, notices)?;
                let id = p_str(p, "block").and_then(parse_id).ok_or(Error::BadAnchor)?;
                let item = p_u64(p, "item").unwrap_or(0) as usize;
                let done = p.get("done").and_then(|v| v.as_bool()).ok_or_else(|| Error::Protocol("done required".into()))?;
                let ev = p_u64(p, "expect_version").ok_or_else(|| Error::Protocol("expect_version required".into()))?;
                let e = self.entry(n)?;
                let cs = e.doc.toggle_task(id, item, done, ev)?;
                let v = api::changeset_with_meta(n, &cs, &e.doc);
                self.notify(n, &v, notices);
                Ok(v)
            }
            "edit" => {
                let n = self.resolve_doc(p, client, notices)?;
                let at = match (p_str(p, "block"), p_str(p, "after")) {
                    (Some(b), None) => crate::doc::EditAt::Block(parse_id(b).ok_or(Error::BadAnchor)?),
                    (None, Some("top")) => crate::doc::EditAt::Top,
                    (None, Some(a)) => crate::doc::EditAt::After(parse_id(a).ok_or(Error::BadAnchor)?),
                    _ => return Err(Error::Protocol("give either block or after".into())),
                };
                let text = p_str(p, "text").ok_or_else(|| Error::Protocol("text required".into()))?.to_string();
                let ev = p_u64(p, "expect_version").ok_or_else(|| Error::Protocol("expect_version required".into()))?;
                let e = self.entry(n)?;
                let cs = e.doc.edit(at, &text, ev)?;
                let v = api::changeset_with_meta(n, &cs, &e.doc);
                self.notify(n, &v, notices);
                Ok(v)
            }
            "set_status" => {
                let n = self.resolve_doc(p, client, notices)?;
                let key = p_str(p, "key").ok_or_else(|| Error::Protocol("key required".into()))?.to_string();
                let value = p_str(p, "value").ok_or_else(|| Error::Protocol("value required".into()))?.to_string();
                let ev = p_u64(p, "expect_version").ok_or_else(|| Error::Protocol("expect_version required".into()))?;
                let e = self.entry(n)?;
                let cs = e.doc.set_status(&key, &value, ev)?;
                let v = api::changeset_with_meta(n, &cs, &e.doc);
                self.notify(n, &v, notices);
                Ok(v)
            }
            "subscribe" => {
                let n = self.resolve_doc(p, client, notices)?;
                self.entry(n)?.subs.insert(client.to_string());
                Ok(json!(true))
            }
            "unsubscribe" => {
                let n = self.resolve_doc(p, client, notices)?;
                self.entry(n)?.subs.remove(client);
                Ok(json!(true))
            }
            "seen" => {
                let n = self.resolve_doc(p, client, notices)?;
                let ids: Option<Vec<u32>> = p
                    .get("blocks")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().and_then(parse_id)).collect());
                let left = self.entry(n)?.doc.mark_seen(ids.as_deref());
                Ok(json!({ "changed": left }))
            }
            "close" => {
                let n = self.resolve_doc(p, client, notices)?;
                let e = self.entry(n)?;
                e.holders.remove(client);
                e.subs.remove(client);
                let gone = e.holders.is_empty() && e.subs.is_empty();
                if gone {
                    self.drop_doc(n);
                }
                Ok(json!(true))
            }
            "stats" => {
                let docs: Vec<Value> = self
                    .docs
                    .iter()
                    .map(|(n, e)| {
                        json!({
                            "doc": n, "path": e.doc.path().to_string_lossy(), "blocks": e.doc.blocks().len(),
                            "bytes": e.doc.source().len(), "index_bytes": e.doc.index_bytes(),
                            "mapped": e.doc.is_mapped(), "holders": e.holders.len(), "subs": e.subs.len(),
                        })
                    })
                    .collect();
                Ok(json!({ "docs": docs }))
            }
            _ => Err(Error::UnknownMethod(method.to_string())),
        }
    }

    fn drop_doc(&mut self, n: u32) {
        if let Some(e) = self.docs.remove(&n) {
            self.by_path.retain(|_, v| *v != n);
            drop(e);
        }
    }

    fn notify(&self, n: u32, cs: &Value, notices: &mut Vec<Notice>) {
        if let Some(e) = self.docs.get(&n) {
            if !e.subs.is_empty() {
                notices.push(Notice {
                    clients: e.subs.iter().cloned().collect(),
                    line: json!({"jsonrpc":"2.0","method":"changed","params":cs}).to_string(),
                });
            }
        }
    }

    fn refresh_doc(&mut self, n: u32, notices: &mut Vec<Notice>) -> Result<Option<Value>> {
        let e = self.entry(n)?;
        match e.doc.refresh() {
            Ok(Some(cs)) => {
                let v = api::changeset_with_meta(n, &cs, &e.doc);
                self.notify(n, &v, notices);
                Ok(Some(v))
            }
            Ok(None) => Ok(None),
            Err(Error::NotFound) => {
                let e = self.docs.get(&n).unwrap();
                if !e.subs.is_empty() {
                    notices.push(Notice {
                        clients: e.subs.iter().cloned().collect(),
                        line: json!({"jsonrpc":"2.0","method":"deleted","params":{"doc":n}}).to_string(),
                    });
                }
                Err(Error::NotFound)
            }
            Err(e) => Err(e),
        }
    }

    /// Refreshes every open document in `dir` (or all when None): called by
    /// the file watcher. Cheap when nothing changed (one stat each).
    pub fn refresh_dir(&mut self, dir: Option<&Path>) -> Vec<Notice> {
        let ids: Vec<u32> = self
            .docs
            .iter()
            .filter(|(_, e)| dir.map(|d| e.doc.real_path().parent() == Some(d)).unwrap_or(true))
            .map(|(n, _)| *n)
            .collect();
        let mut notices = Vec::new();
        for n in ids {
            let _ = self.refresh_doc(n, &mut notices);
        }
        notices
    }

    /// Picks up seen marks other processes wrote (the watcher calls this on
    /// changes in the seen store folder) and tells subscribers.
    pub fn sync_seen_all(&mut self) -> Vec<Notice> {
        let mut notices = Vec::new();
        for (n, e) in self.docs.iter_mut() {
            if e.doc.sync_seen() && !e.subs.is_empty() {
                notices.push(Notice {
                    clients: e.subs.iter().cloned().collect(),
                    line: json!({"jsonrpc":"2.0","method":"seen","params":{"doc":n,"unseen":e.doc.unseen(),"removed_unseen":e.doc.removed_unseen()}}).to_string(),
                });
            }
        }
        notices
    }

    /// A client went away: release what it held.
    pub fn release_client(&mut self, client: &str) {
        let mut gone = Vec::new();
        for (n, e) in self.docs.iter_mut() {
            e.holders.remove(client);
            e.subs.remove(client);
            if e.holders.is_empty() && e.subs.is_empty() {
                gone.push(*n);
            }
        }
        for n in gone {
            self.drop_doc(n);
        }
    }

    /// Closes idle documents nobody can still be using: those held only by
    /// the anonymous caller after `anon_idle`, and those whose holders have
    /// no attached notification stream after `orphan_idle`.
    pub fn sweep(&mut self, anon_idle: Duration, orphan_idle: Duration, attached: &HashSet<String>) -> usize {
        let now = Instant::now();
        let gone: Vec<u32> = self
            .docs
            .iter()
            .filter(|(_, e)| {
                let idle = now.duration_since(e.last_used);
                let live_subs = e.subs.iter().any(|c| attached.contains(c));
                let only_anon = e.holders.iter().all(|h| h == ANON);
                let none_attached = e.holders.iter().all(|h| h == ANON || !attached.contains(h));
                !live_subs && ((only_anon && idle >= anon_idle) || (none_attached && idle >= orphan_idle))
            })
            .map(|(n, _)| *n)
            .collect();
        let k = gone.len();
        for n in gone {
            self.drop_doc(n);
        }
        k
    }

    pub fn is_idle(&self) -> bool {
        self.docs.is_empty()
    }
}
