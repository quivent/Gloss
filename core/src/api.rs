//! JSON shapes of protocol 1 (SPECIFICATION §6.1), shared by the RPC server
//! and the C ABI so both frontends see exactly the same data.

use crate::doc::{id_str, Anchor, ChangeSet, Doc};
use crate::error::Result;
use crate::render;
use crate::scan::Kind;
use serde_json::{json, Map, Value};

pub const PROTOCOL: u32 = 1;
pub const FEATURES: &[&str] = &[
    "window", "ops", "outline", "progress", "search", "toggle_task", "set_status", "seen", "images",
    "subscribe", "block", "tasks", "slugs",
];

/// Title and front-matter status values, sent with every ChangeSet so a
/// frontend never re-opens the document to refresh its header.
pub fn meta(d: &Doc) -> Value {
    let mut m = Map::new();
    if let Some(t) = d.title() {
        m.insert("title".into(), json!(t));
    }
    for (k, v) in d.front_matter() {
        if k != "title" {
            m.insert(k, json!(v));
        }
    }
    Value::Object(m)
}

pub fn changeset_with_meta(doc_no: u32, cs: &ChangeSet, d: &Doc) -> Value {
    let mut v = changeset(doc_no, cs);
    v["meta"] = meta(d);
    v
}

pub fn changeset(doc_no: u32, cs: &ChangeSet) -> Value {
    json!({
        "doc": doc_no,
        "version": cs.version,
        "removed": cs.removed.iter().map(|&i| id_str(i)).collect::<Vec<_>>(),
        "inserted": cs.inserted.iter().map(|(i, a)| json!({ "id": id_str(*i), "after": a.map(id_str) })).collect::<Vec<_>>(),
        "changed": cs.changed.iter().map(|&i| id_str(i)).collect::<Vec<_>>(),
        "tail": cs.tail,
        "focus": cs.focus().map(id_str),
        "progress": { "done": cs.done, "total": cs.total },
        "unseen": cs.unseen,
        "removed_unseen": cs.removed_unseen,
    })
}

pub fn summary(doc_no: u32, d: &Doc) -> Value {
    let mut m = Map::new();
    m.insert("doc".into(), json!(doc_no));
    m.insert("path".into(), json!(d.path().to_string_lossy()));
    m.insert("version".into(), json!(d.version()));
    m.insert("blocks".into(), json!(d.blocks().len()));
    m.insert("bytes".into(), json!(d.source().len()));
    if let Some(t) = d.title() {
        m.insert("title".into(), json!(t));
    }
    for (k, v) in d.front_matter() {
        if k != "title" {
            m.insert(k, json!(v));
        }
    }
    let (done, total) = d.progress_total();
    if total > 0 {
        m.insert("progress".into(), json!({ "done": done, "total": total }));
    }
    m.insert("unseen".into(), json!(d.unseen()));
    m.insert("removed_unseen".into(), json!(d.removed_unseen()));
    m.insert("mapped".into(), json!(d.is_mapped()));
    Value::Object(m)
}

pub struct WindowArgs {
    pub anchor: Anchor,
    pub before: usize,
    pub after: usize,
    pub max_bytes: usize,
    pub ops: bool,
    /// Leave a leading front-matter block out of the window (its values are
    /// in the open/summary result).
    pub skip_front_matter: bool,
    /// Return the block list only: no `markdown`, `refs` or `images`
    /// (navigation, e.g. finding the next changed block).
    pub no_text: bool,
    /// Rewrite relative link and image targets in `markdown` and `refs` as
    /// absolute `file://` URLs, so surfaces that only press absolute links
    /// can follow them.
    pub file_links: bool,
    /// Headings whose sections are folded: skipped in the window (§4.9).
    pub fold: Vec<u32>,
}

impl Default for WindowArgs {
    fn default() -> Self {
        WindowArgs {
            anchor: Anchor::Top,
            before: 20,
            after: 60,
            max_bytes: 60_000,
            ops: false,
            skip_front_matter: false,
            no_text: false,
            file_links: false,
            fold: Vec::new(),
        }
    }
}

/// What a continuation chunk needs in front of it to render as what it is: a
/// fence's opening line, a table's header and delimiter rows. Empty otherwise.
fn cont_header(d: &Doc, row: usize) -> String {
    let blocks = d.blocks();
    let b = &blocks[row];
    if b.flags & crate::scan::F_CONT == 0 || !matches!(b.kind(), Kind::Fence | Kind::Table) {
        return String::new();
    }
    let mut h = row;
    while h > 0 && blocks[h].flags & crate::scan::F_CONT != 0 {
        h -= 1;
    }
    let head = d.block_bytes(&blocks[h]);
    let lines = if b.kind() == Kind::Fence { 1 } else { 2 };
    let mut end = 0;
    for _ in 0..lines {
        match memchr::memchr(b'\n', &head[end..]) {
            Some(i) => end += i + 1,
            None => end = head.len(),
        }
    }
    let mut s = String::from_utf8_lossy(&head[..end]).into_owned();
    if !s.ends_with('\n') {
        s.push('\n');
    }
    s
}

/// Footnote labels cited in `text` (`[^label]`, not definitions).
fn footnote_labels(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("[^") {
        let after = &rest[i + 2..];
        match after.find(']') {
            Some(j) if j > 0 && !after[..j].contains(char::is_whitespace) => {
                let is_def = after[j + 1..].starts_with(':');
                let l = after[..j].to_string();
                if !is_def && !out.contains(&l) {
                    out.push(l);
                }
                rest = &after[j + 1..];
            }
            _ => rest = after,
        }
    }
    out
}

/// `scheme:` or `//host` or `#fragment` or `/abs` targets are left alone.
fn is_relative(href: &str) -> bool {
    if href.is_empty() || href.starts_with('#') || href.starts_with('/') || href.starts_with('<') {
        return false;
    }
    match href.find(':') {
        Some(c) => href[..c].contains('/') || href[..c].contains('.'),
        None => true,
    }
}


fn file_url(dir: &std::path::Path, href: &str) -> String {
    let (path, frag) = match href.find('#') {
        Some(i) => (&href[..i], &href[i..]),
        None => (href, ""),
    };
    // Markdown targets are often already percent-encoded (`a%20b.md`):
    // decode first, so the URL is encoded exactly once.
    let decoded = render::percent_decode(path);
    let mut abs = dir.to_path_buf();
    for c in std::path::Path::new(&decoded).components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                abs.pop();
            }
            other => abs.push(other),
        }
    }
    let mut out = String::from("file://");
    for b in abs.to_string_lossy().bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out.push_str(frag);
    out
}

/// Destinations of `[label]: dest` definitions in `text` (the parser
/// reports none for a definition, and none for a reference link whose
/// definition is elsewhere).
fn def_targets(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (_, r) in crate::scan::ref_labels(text.as_bytes()) {
        let def = &text[r];
        if let Some(i) = def.find("]:") {
            let rest = def[i + 2..].trim_start();
            let dest = if let Some(stripped) = rest.strip_prefix('<') {
                stripped.split('>').next().unwrap_or("")
            } else {
                rest.split_whitespace().next().unwrap_or("")
            };
            if !dest.is_empty() {
                out.push(dest.to_string());
            }
        }
    }
    out
}

/// Rewrites the relative targets of links, images and definitions in `text`
/// (and `#fragment` links within the document, as `file://<doc>#fragment`).
fn rewrite_links(text: &str, dir: &std::path::Path, doc_name: &str) -> String {
    let mut hrefs = render::link_targets(text);
    for d in def_targets(text) {
        if !hrefs.contains(&d) {
            hrefs.push(d);
        }
    }
    hrefs.sort_by_key(|s| std::cmp::Reverse(s.len()));
    let mut out = text.to_string();
    for h in hrefs {
        let url = if h.starts_with('#') && h.len() > 1 {
            file_url(dir, &format!("{doc_name}{h}"))
        } else if is_relative(&h) {
            file_url(dir, &h)
        } else {
            continue;
        };
        out = out
            .replace(&format!("]({h}"), &format!("]({url}"))
            .replace(&format!("](<{h}>"), &format!("](<{url}>"))
            .replace(&format!("]: {h}"), &format!("]: {url}"))
            .replace(&format!("]: <{h}>"), &format!("]: <{url}>"));
    }
    out
}

pub fn window(d: &Doc, a: &WindowArgs) -> Result<Value> {
    let (rows_all, anchor_row, folds) = if a.fold.is_empty() {
        let r = d.window_range(a.anchor, a.before, a.after, a.max_bytes)?;
        ((r.start..r.end).collect::<Vec<_>>(), r.anchor, Vec::new())
    } else {
        d.window_rows(a.anchor, a.before, a.after, a.max_bytes, &a.fold)?
    };
    let mut r = crate::doc::WindowRange {
        start: rows_all.first().copied().unwrap_or(0),
        end: rows_all.last().map(|x| x + 1).unwrap_or(0),
        anchor: anchor_row,
    };
    if a.skip_front_matter && r.start == 0 && d.blocks().first().map(|b| b.kind() == Kind::FrontMatter).unwrap_or(false) {
        r.start = 1;
        if r.end < 1 {
            r.end = 1;
        }
        if r.anchor == 0 && d.blocks().len() > 1 {
            r.anchor = 1;
        }
    }
    let rows: Vec<usize> = rows_all.into_iter().filter(|&x| x >= r.start).collect();
    let folded_at: std::collections::HashMap<usize, usize> = folds.iter().copied().collect();
    let doc_dir = d.real_path().parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let doc_name = d.real_path().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let raw = if a.no_text { String::new() } else { d.slice_text(r.start, r.end) };
    let defs = if !a.no_text {
        d.ref_defs(&raw)
    } else if a.ops {
        d.ref_defs(&d.slice_text(r.start, r.end))
    } else {
        Vec::new()
    };
    let mut refs: String = defs
        .iter()
        .filter(|(_, _, i)| *i < r.start || *i >= r.end)
        .map(|(_, def, _)| format!("{def}\n"))
        .collect();
    if a.file_links && !refs.is_empty() {
        refs = rewrite_links(&refs, &doc_dir, &doc_name);
    }
    // `markdown` is rebuilt block by block so that each block's `at` (byte
    // offset into it) stays right after links are rewritten.
    let mut markdown = String::new();
    let mut prev_end: Option<usize> = None;
    let mut prev_row: Option<usize> = None;
    let mut blocks = Vec::with_capacity(rows.len());
    let mut images = Vec::new();
    for &i in &rows {
        let b = &d.blocks()[i];
        let mut o = Map::new();
        o.insert("id".into(), json!(id_str(b.id)));
        o.insert("kind".into(), json!(b.kind().name()));
        if b.kind() == Kind::Heading {
            o.insert("level".into(), json!(b.level));
        }
        let (dn, tt) = d.tasks_of(b);
        if tt > 0 {
            o.insert("tasks".into(), json!([dn, tt]));
        }
        if !b.is_seen() {
            o.insert("changed".into(), json!(true));
        }
        o.insert("bytes".into(), json!(b.len));
        if let Some(n) = folded_at.get(&i) {
            o.insert("folded".into(), json!(n));
        }
        if a.no_text && !a.ops {
            blocks.push(Value::Object(o));
            continue;
        }
        let header = cont_header(d, i);
        let body = String::from_utf8_lossy(d.block_bytes(b));
        // Render ops always parse a continuation with its header; the Markdown
        // slice gets it only when the chunk before is not drawn right above.
        let text: std::borrow::Cow<str> = if header.is_empty() { body.clone() } else { format!("{header}{body}").into() };
        if !a.no_text {
            if let Some(pe) = prev_end {
                if prev_row.map(|p| p + 1 == i).unwrap_or(false) {
                    markdown.push_str(&String::from_utf8_lossy(&d.source()[pe..b.offset as usize]));
                } else {
                    markdown.push_str("\n\n"); // a folded section was skipped here
                }
            }
            o.insert("at".into(), json!(markdown.len()));
            let shown: &str = if !header.is_empty() && prev_row.map(|p| p + 1 == i).unwrap_or(false) { &body } else { &text };
            if a.file_links && (shown.contains("](") || shown.contains("]:")) {
                markdown.push_str(&rewrite_links(shown, &doc_dir, &doc_name));
            } else {
                markdown.push_str(shown);
            }
            o.insert("end".into(), json!(markdown.len()));
            prev_end = Some(b.end());
            prev_row = Some(i);
        }
        // Each block is parsed alone: give it the definitions it uses, and a
        // stub for each footnote it cites (the note itself is its own block).
        let mut block_refs: String = if defs.is_empty() || !text.contains('[') {
            String::new()
        } else {
            let used = crate::doc::bracket_labels(&text);
            defs.iter().filter(|(l, _, _)| used.contains(l)).map(|(_, def, _)| format!("{def}\n")).collect()
        };
        if a.ops && b.kind() != Kind::Footnote {
            for label in footnote_labels(&text) {
                block_refs.push_str(&format!("[^{label}]: .\n"));
            }
        }
        let block_refs = block_refs.as_str();
        if a.ops {
            let (ops, imgs) = render::block_ops(&text, block_refs);
            o.insert("ops".into(), Value::Array(ops));
            for im in imgs {
                images.push(image_json(&doc_dir, b.id, &im));
            }
        } else if !a.no_text && text.contains("![") {
            for im in render::block_images(&text, block_refs) {
                images.push(image_json(&doc_dir, b.id, &im));
            }
        }
        blocks.push(Value::Object(o));
    }
    let mut v = json!({
        "version": d.version(),
        "anchor": d.blocks().get(r.anchor).map(|b| id_str(b.id)),
        "index": r.start,
        "count": d.blocks().len(),
        "blocks": blocks,
        "has_before": r.start > 0,
        "has_after": r.end < d.blocks().len(),
    });
    if !a.fold.is_empty() {
        v["folds"] = json!(folds.iter().map(|&(h, _)| id_str(d.blocks()[h].id)).collect::<Vec<_>>());
    }
    if !a.no_text {
        v["markdown"] = json!(markdown);
        v["refs"] = json!(refs);
    }
    if !a.no_text || a.ops {
        v["images"] = json!(images);
    }
    Ok(v)
}

fn image_json(dir: &std::path::Path, block: u32, im: &render::ImageRef) -> Value {
    let r = render::resolve_image(dir, im);
    json!({
        "block": id_str(block),
        "src": r.src,
        "alt": r.alt,
        "remote": r.remote,
        "path": r.path,
        "width": r.width,
        "height": r.height,
        "format": r.format,
    })
}

pub fn outline(d: &Doc, depth: u8) -> Value {
    let slugs: std::collections::HashMap<usize, String> = d.heading_slugs().into_iter().collect();
    let hs: Vec<Value> = d
        .outline(depth)
        .into_iter()
        .map(|h| {
            let mut o = json!({ "id": id_str(h.id), "level": h.level, "text": h.text, "slug": slugs.get(&h.index) });
            if h.total > 0 {
                o["done"] = json!(h.done);
                o["total"] = json!(h.total);
            }
            o
        })
        .collect();
    json!({ "headings": hs })
}

/// Compact on purpose (budget B12): only sections that hold tasks, to level 3.
pub fn progress(d: &Doc) -> Value {
    let (done, total) = d.progress_total();
    let sections: Vec<Value> = d
        .outline(3)
        .into_iter()
        .filter(|h| h.total > 0)
        .map(|h| json!({ "heading": h.text, "level": h.level, "done": h.done, "total": h.total }))
        .collect();
    json!({ "done": done, "total": total, "sections": sections })
}

pub fn search(d: &Doc, q: &str, limit: usize, from: usize) -> Value {
    let (hits, cont) = d.search(q, limit, from);
    json!({
        "hits": hits.iter().map(|&(bi, off)| {
            let b = d.blocks()[bi];
            json!({ "block": id_str(b.id), "offset": off, "context": context_line(d.block_bytes(&b), off, q.len()) })
        }).collect::<Vec<_>>(),
        "cont": cont,
    })
}

/// The line around a hit, at most about 160 characters, for result lists.
fn context_line(block: &[u8], off: usize, qlen: usize) -> String {
    let off = off.min(block.len());
    let ls = block[..off].iter().rposition(|&c| c == b'\n').map(|i| i + 1).unwrap_or(0);
    let le = block[off..].iter().position(|&c| c == b'\n').map(|i| off + i).unwrap_or(block.len());
    let start = if off - ls > 70 { off - 70 } else { ls };
    let end = (off + qlen + 90).min(le);
    let mut s = String::from_utf8_lossy(&block[start..end]).trim().to_string();
    if start > ls {
        s.insert(0, '…');
    }
    if end < le {
        s.push('…');
    }
    s
}

/// Every task item in the document, with its text and section, for task
/// lists that cover the whole document (not only a window). At most 5,000.
pub fn tasks(d: &Doc) -> Value {
    let mut out = Vec::new();
    let mut heading = String::new();
    for b in d.blocks() {
        if b.kind() == Kind::Heading {
            heading = d.heading_plain(b);
            continue;
        }
        if b.flags & crate::scan::F_HAS_TASKS == 0 {
            continue;
        }
        let text = String::from_utf8_lossy(d.block_bytes(b));
        let (ops, _) = render::block_ops(&text, "");
        let mut cur: Option<(bool, u64, String)> = None;
        let flush = |cur: &mut Option<(bool, u64, String)>, out: &mut Vec<Value>| {
            if let Some((done, item, t)) = cur.take() {
                out.push(json!({ "block": id_str(b.id), "item": item, "done": done, "text": t.trim(), "heading": heading }));
            }
        };
        for op in ops {
            match (op.get(0).and_then(|v| v.as_str()), op.get(1), op.get(2)) {
                (Some("task"), Some(done), Some(item)) => {
                    flush(&mut cur, &mut out);
                    cur = Some((done.as_bool().unwrap_or(false), item.as_u64().unwrap_or(0), String::new()));
                }
                (Some("t") | Some("c"), Some(t), _) => {
                    if let (Some(c), Some(s)) = (cur.as_mut(), t.as_str()) {
                        c.2.push_str(s);
                    }
                }
                (Some("sb") | Some("hb"), _, _) => {
                    if let Some(c) = cur.as_mut() {
                        c.2.push(' ');
                    }
                }
                (Some("e"), Some(tag), _) if tag == "item" => flush(&mut cur, &mut out),
                _ => {}
            }
        }
        flush(&mut cur, &mut out);
        if out.len() >= 5000 {
            break;
        }
    }
    let done = out.iter().filter(|t| t["done"] == true).count();
    json!({ "done": done, "total": out.len(), "tasks": out })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn file_links_encode_once_and_cover_definitions() {
        let dir = Path::new("/docs/my notes");
        let out = rewrite_links("[a](sub/a%20b.md) [x][r] ![i](<img dir/c.png>) [s](#phase-2)\n\n[r]: other.md \"T\"\n[w]: https://example.com\n", dir, "spec.md");
        assert!(out.contains("[s](file:///docs/my%20notes/spec.md#phase-2)"), "{out}");
        assert!(out.contains("](file:///docs/my%20notes/sub/a%20b.md)"), "{out}");
        assert!(out.contains("[r]: file:///docs/my%20notes/other.md \"T\""), "{out}");
        assert!(out.contains("](<file:///docs/my%20notes/img%20dir/c.png>)"), "{out}");
        assert!(out.contains("[w]: https://example.com"), "{out}");
        assert!(!out.contains("%25"), "{out}");
    }
}
