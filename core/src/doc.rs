//! A document: its snapshot, its block index and everything derived on demand.

use crate::error::{Error, Result};
use crate::mmap::{self, Fingerprint, Source};
use crate::scan::{self, Kind, Scanned, F_CONT, F_HAS_REFS, F_HAS_TASKS, F_SETEXT, F_TASKS_OVERFLOW};
use crate::seen;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use xxhash_rust::xxh3::xxh3_64;

/// Seen by the reader (no change mark). Stored in `flags`, so change marks
/// cost no memory beyond the index.
pub const F_SEEN: u8 = 64;

/// One index record: 24 bytes per block, the only per-document structure
/// that grows with the document.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub offset: u32,
    pub len: u32,
    pub hash: u64,
    pub id: u32,
    pub kind: u8,
    pub level: u8,
    pub flags: u8,
    /// done (high nibble) | total (low nibble); F_TASKS_OVERFLOW when either exceeds 15.
    pub tasks: u8,
}

const _: () = assert!(std::mem::size_of::<Block>() == 24);

impl Block {
    pub fn end(&self) -> usize {
        self.offset as usize + self.len as usize
    }
    pub fn kind(&self) -> Kind {
        Kind::from_u8(self.kind)
    }
    pub fn range(&self) -> std::ops::Range<usize> {
        self.offset as usize..self.end()
    }
    pub fn is_seen(&self) -> bool {
        self.flags & F_SEEN != 0
    }
}

pub fn id_str(id: u32) -> String {
    format!("b-{:08x}", id)
}

pub fn parse_id(s: &str) -> Option<u32> {
    u32::from_str_radix(s.strip_prefix("b-")?, 16).ok()
}

fn id_from_hash(h: u64) -> u32 {
    let x = (h ^ (h >> 32)) as u32;
    if x == 0 { 1 } else { x }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Top,
    Tail,
    Id(u32),
    Offset(usize),
    Index(usize),
    /// A heading by its GitHub-style slug (`h:<slug>` or `#<slug>`), hashed.
    Slug(u64),
}

/// GitHub-style heading slug: lower case, letters/digits/`-`/`_` kept,
/// spaces to `-`, other punctuation dropped. Duplicates get `-1`, `-2`.
pub fn slugify(text: &str) -> String {
    let mut s = String::with_capacity(text.len());
    for c in text.trim().chars() {
        if c.is_alphanumeric() || c == '-' || c == '_' {
            s.extend(c.to_lowercase());
        } else if c == ' ' {
            s.push('-');
        }
    }
    s
}

impl Anchor {
    pub fn parse(s: &str) -> Result<Anchor> {
        Ok(match s {
            "top" | "" => Anchor::Top,
            "tail" => Anchor::Tail,
            _ if s.starts_with("b-") => Anchor::Id(parse_id(s).ok_or(Error::BadAnchor)?),
            _ if s.starts_with("o:") => Anchor::Offset(s[2..].parse().map_err(|_| Error::BadAnchor)?),
            _ if s.starts_with("i:") => Anchor::Index(s[2..].parse().map_err(|_| Error::BadAnchor)?),
            _ if s.starts_with("h:") || s.starts_with('#') => {
                let raw = s.strip_prefix("h:").or_else(|| s.strip_prefix('#')).unwrap_or(s);
                let slug = crate::render::percent_decode(raw).to_lowercase();
                Anchor::Slug(xxh3_64(slug.as_bytes()))
            }
            _ => return Err(Error::BadAnchor),
        })
    }
}

/// Where an edit goes (SPECIFICATION §4.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditAt {
    /// Replace this block's source; empty text deletes the block.
    Block(u32),
    /// Insert new blocks after this one.
    After(u32),
    /// Insert new blocks at the top, after any front matter.
    Top,
}

/// The largest text one edit may write.
pub const MAX_EDIT: usize = 4 << 20;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeSet {
    pub version: u64,
    pub removed: Vec<u32>,
    /// (new id, id of the block before it, if any)
    pub inserted: Vec<(u32, Option<u32>)>,
    pub changed: Vec<u32>,
    pub tail: bool,
    pub done: u32,
    pub total: u32,
    pub unseen: usize,
    pub removed_unseen: u32,
}

impl ChangeSet {
    pub fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.inserted.is_empty() && self.changed.is_empty()
    }
    /// The block follow mode should scroll to.
    pub fn focus(&self) -> Option<u32> {
        self.inserted.last().map(|x| x.0).or_else(|| self.changed.last().copied())
    }
}

#[derive(Clone, Debug)]
pub struct Heading {
    pub id: u32,
    pub index: usize,
    pub level: u8,
    pub text: String,
    pub done: u32,
    pub total: u32,
}

/// The rows a folded window draws, its anchor row, and each fold applied as
/// (heading row, blocks hidden).
pub type WindowRows = (Vec<usize>, usize, Vec<(usize, usize)>);

#[derive(Clone, Debug)]
pub struct WindowRange {
    pub start: usize,
    pub end: usize, // exclusive
    pub anchor: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct OpenOptions {
    /// Read and write the shared seen store (change marks across sessions).
    pub seen_store: bool,
}

impl Default for OpenOptions {
    fn default() -> Self {
        OpenOptions { seen_store: true }
    }
}

pub struct Doc {
    path: PathBuf,
    real: PathBuf,
    src: Source,
    fp: Fingerprint,
    blocks: Vec<Block>,
    version: u64,
    opts: OpenOptions,
    deleted: bool,
    /// Link reference definitions (label, block row, byte range), built on
    /// first use per version: a window then costs O(window), not O(document).
    refs_cache: std::cell::OnceCell<Vec<(String, u32, std::ops::Range<usize>)>>,
    /// The seen store entry's mtime when this process last read or wrote it.
    seen_mtime: Option<(u64, std::time::SystemTime)>,
    /// Blocks removed since the reader last marked everything seen: removed
    /// text leaves a trace (a count) instead of vanishing silently.
    removed_unseen: u32,
}

fn to_block(s: &Scanned, src: &[u8]) -> Block {
    let bytes = &src[s.offset..s.offset + s.len];
    let (tasks, overflow) = if s.total > 0 {
        if s.done <= 15 && s.total <= 15 {
            (((s.done as u8) << 4) | s.total as u8, 0)
        } else {
            (0, F_TASKS_OVERFLOW)
        }
    } else {
        (0, 0)
    };
    let h = xxh3_64(bytes);
    Block {
        offset: s.offset as u32,
        len: s.len as u32,
        hash: h,
        id: id_from_hash(h),
        kind: s.kind as u8,
        level: s.level,
        flags: s.flags | overflow,
        tasks,
    }
}

fn is_ws(b: &[u8]) -> bool {
    b.iter().all(|&c| matches!(c, b' ' | b'\t' | b'\r' | b'\n'))
}

impl Doc {
    pub fn open(path: &Path) -> Result<Doc> {
        Doc::open_with(path, OpenOptions::default())
    }

    pub fn open_with(path: &Path, opts: OpenOptions) -> Result<Doc> {
        let path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()?.join(path)
        };
        if path.to_str().is_none() {
            return Err(Error::NotUtf8Path);
        }
        let real = fs::canonicalize(&path).map_err(Error::from_open)?;
        if !fs::metadata(&real).map_err(Error::from_open)?.is_file() {
            return Err(Error::NotFound);
        }
        let (src, fp) = mmap::load(&real).map_err(Error::from_open)?;
        let mut doc = Doc { path, real, src, fp, blocks: Vec::new(), version: 1, opts, deleted: false, refs_cache: Default::default(), seen_mtime: None, removed_unseen: 0 };
        doc.full_scan();
        if opts.seen_store {
            doc.seen_mtime = seen::modified(&doc.real);
            match seen::load(&doc.real) {
                Some(set) => {
                    for b in &mut doc.blocks {
                        if set.binary_search(&b.hash).is_ok() {
                            b.flags |= F_SEEN;
                        }
                    }
                }
                None => {
                    // First look: everything present now is the baseline.
                    for b in &mut doc.blocks {
                        b.flags |= F_SEEN;
                    }
                    let _ = doc.save_seen();
                }
            }
        } else {
            for b in &mut doc.blocks {
                b.flags |= F_SEEN;
            }
        }
        Ok(doc)
    }

    fn full_scan(&mut self) {
        let src: &[u8] = &self.src;
        let mut blocks = Vec::new();
        scan::scan(src, 0, |s| {
            blocks.push(to_block(&s, src));
            true
        });
        blocks.shrink_to_fit();
        dedupe_ids(&mut blocks, &[]);
        self.blocks = blocks;
    }

    // ---- accessors ------------------------------------------------------

    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn real_path(&self) -> &Path {
        &self.real
    }
    pub fn version(&self) -> u64 {
        self.version
    }
    pub fn fingerprint(&self) -> Fingerprint {
        self.fp
    }
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }
    pub fn source(&self) -> &[u8] {
        &self.src
    }
    pub fn is_mapped(&self) -> bool {
        self.src.is_mapped()
    }
    pub fn is_deleted(&self) -> bool {
        self.deleted
    }
    pub fn index_bytes(&self) -> usize {
        self.blocks.capacity() * std::mem::size_of::<Block>()
    }
    pub fn block_bytes(&self, b: &Block) -> &[u8] {
        &self.src[b.range()]
    }
    pub fn find(&self, id: u32) -> Option<usize> {
        self.blocks.iter().position(|b| b.id == id)
    }
    pub fn block_at_offset(&self, off: usize) -> Option<usize> {
        if self.blocks.is_empty() {
            return None;
        }
        let i = self.blocks.partition_point(|b| (b.offset as usize) <= off);
        Some(i.saturating_sub(1))
    }

    pub fn tasks_of(&self, b: &Block) -> (u32, u32) {
        if b.flags & F_HAS_TASKS == 0 {
            (0, 0)
        } else if b.flags & F_TASKS_OVERFLOW != 0 {
            scan::count_tasks(&self.src, b.offset as usize, b.end())
        } else {
            ((b.tasks >> 4) as u32, (b.tasks & 15) as u32)
        }
    }

    pub fn progress_total(&self) -> (u32, u32) {
        let mut d = 0;
        let mut t = 0;
        for b in &self.blocks {
            let (x, y) = self.tasks_of(b);
            d += x;
            t += y;
        }
        (d, t)
    }

    pub fn unseen(&self) -> usize {
        self.blocks.iter().filter(|b| !b.is_seen()).count()
    }

    // ---- refresh ----------------------------------------------------------

    /// Brings the index up to date with the file. `None` when nothing changed.
    pub fn refresh(&mut self) -> Result<Option<ChangeSet>> {
        let fp = match Fingerprint::stat(&self.real) {
            Ok(fp) => fp,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.deleted = true;
                return Err(Error::NotFound);
            }
            Err(e) => return Err(e.into()),
        };
        self.deleted = false;
        if fp == self.fp {
            return Ok(None);
        }
        let (src, fp) = mmap::load(&self.real).map_err(Error::from_open)?;
        let cs = self.apply_new_source(src, fp);
        Ok(if cs.is_empty() { None } else { Some(cs) })
    }

    fn apply_new_source(&mut self, src: Source, fp: Fingerprint) -> ChangeSet {
        let new: &[u8] = &src;
        let old = &self.blocks;
        let old_len = self.src.len();
        let new_len = new.len();
        let delta = new_len as i64 - old_len as i64;

        // 1. Unchanged prefix: blocks whose bytes and preceding gap are intact.
        let mut i = 0;
        let mut prev_end = 0usize;
        while i < old.len() {
            let b = &old[i];
            if b.end() > new_len || !is_ws(&new[prev_end..b.offset as usize]) {
                break;
            }
            if xxh3_64(&new[b.range()]) != b.hash {
                break;
            }
            prev_end = b.end();
            i += 1;
        }
        let first_changed = i;

        // 2. Unchanged suffix, in shifted coordinates, never overlapping the prefix.
        let prefix_end_new = if first_changed > 0 { old[first_changed - 1].end() } else { 0 };
        let mut j = old.len();
        let mut next_start_new = new_len; // start of the block after (new coords) or EOF
        while j > first_changed {
            let b = &old[j - 1];
            let off = b.offset as i64 + delta;
            if off < prefix_end_new as i64 {
                break;
            }
            let off = off as usize;
            let end = off + b.len as usize;
            if end > next_start_new || !is_ws(&new[end..next_start_new]) {
                break;
            }
            if xxh3_64(&new[off..end]) != b.hash {
                break;
            }
            next_start_new = off;
            j -= 1;
        }

        // 3. Rescan from two blocks before the first change (a change can let
        //    the previous block absorb what follows), until we meet an old
        //    block start at or after the unchanged suffix.
        let mut rs = first_changed.saturating_sub(2);
        // A continuation chunk is no restart point: back up to its head.
        while rs > 0 && rs < old.len() && old[rs].flags & F_CONT != 0 {
            rs -= 1;
        }
        // Whether the file opens with front matter depends on lines up to
        // FRONT_MATTER_REACH below its first `---`: rescan from the top.
        let starts_fm = |b: &[u8]| b.starts_with(b"---\n") || b.starts_with(b"---\r\n");
        if (starts_fm(new) || starts_fm(&self.src))
            && (first_changed >= old.len() || (old[first_changed].offset as usize) <= scan::FRONT_MATTER_REACH)
            && prefix_end_new <= scan::FRONT_MATTER_REACH
        {
            rs = 0;
        }
        // Block rs's start is only trustworthy when it lies in the verified
        // prefix (rs < first_changed); from block 0, start at byte 0: an edit
        // in the leading blank lines moves it.
        let scan_from = if rs == 0 {
            0
        } else if rs < old.len() {
            old[rs].offset as usize
        } else {
            prefix_end_new.min(new_len)
        };
        // shifted starts of suffix candidates j..old.len()
        let mut fresh: Vec<Block> = Vec::new();
        let mut resync: Option<usize> = None;
        {
            let mut k = j;
            scan::scan(new, scan_from, |s| {
                while k < old.len() && ((old[k].offset as i64 + delta) as usize) < s.offset {
                    k += 1;
                }
                let b = to_block(&s, new);
                if k < old.len() && (old[k].offset as i64 + delta) as usize == s.offset {
                    // Same start, fresh state, identical bytes after: the rest
                    // is unchanged. Checked, not assumed: front matter means
                    // something only at offset 0.
                    let o = &old[k];
                    if o.flags & F_CONT == 0 && o.len == b.len && o.hash == b.hash && o.kind == b.kind && o.level == b.level && (o.flags & !F_SEEN) == b.flags {
                        resync = Some(k);
                        return false;
                    }
                }
                fresh.push(b);
                true
            });
        }
        let tail_from = resync.unwrap_or(old.len());

        // 4. Match old region [rs, tail_from) with the fresh blocks.
        let old_region = &old[rs..tail_from];
        let mut by_hash: HashMap<u64, VecDeque<usize>> = HashMap::new();
        for (x, b) in old_region.iter().enumerate() {
            by_hash.entry(b.hash).or_default().push_back(x);
        }
        let mut matched_old: Vec<Option<usize>> = vec![None; fresh.len()];
        let mut last = 0usize;
        let mut any = false;
        for (y, b) in fresh.iter().enumerate() {
            if let Some(q) = by_hash.get_mut(&b.hash) {
                while let Some(&x) = q.front() {
                    if any && x <= last {
                        q.pop_front();
                        continue;
                    }
                    q.pop_front();
                    matched_old[y] = Some(x);
                    last = x;
                    any = true;
                    break;
                }
            }
        }
        drop(by_hash);

        let mut cs = ChangeSet::default();
        let mut out: Vec<Block> = Vec::with_capacity(rs + fresh.len() + (old.len() - tail_from));
        out.extend_from_slice(&old[..rs]);
        let mut need_id: Vec<usize> = Vec::new(); // indexes in `out` of inserted blocks
        let mut ox = 0usize; // next unconsumed old-region index
        let mut y = 0usize;
        while y < fresh.len() || ox < old_region.len() {
            // next anchor (matched pair) at or after y
            let next_match = (y..fresh.len()).find(|&t| matched_old[t].is_some());
            let (y_end, x_end) = match next_match {
                Some(t) => (t, matched_old[t].unwrap()),
                None => (fresh.len(), old_region.len()),
            };
            // unmatched runs: fresh[y..y_end], old_region[ox..x_end]
            let nf = y_end - y;
            let no = x_end.saturating_sub(ox);
            let paired = nf.min(no);
            for p in 0..paired {
                let mut b = fresh[y + p];
                b.id = old_region[ox + p].id;
                b.flags &= !F_SEEN;
                cs.changed.push(b.id);
                out.push(b);
            }
            for p in paired..nf {
                let mut b = fresh[y + p];
                b.flags &= !F_SEEN;
                need_id.push(out.len());
                out.push(b);
            }
            for p in paired..no {
                cs.removed.push(old_region[ox + p].id);
            }
            match next_match {
                Some(t) => {
                    let ob = &old_region[x_end];
                    let mut b = fresh[t];
                    b.id = ob.id;
                    b.flags = (b.flags & !F_SEEN) | (ob.flags & F_SEEN);
                    out.push(b);
                    y = t + 1;
                    ox = x_end + 1;
                }
                None => {
                    y = fresh.len();
                    ox = old_region.len();
                }
            }
        }
        for b in &old[tail_from..] {
            let mut b = *b;
            b.offset = (b.offset as i64 + delta) as u32;
            out.push(b);
        }

        // 5. Unique ids for the inserted blocks.
        assign_new_ids(&mut out, &need_id);
        for &ix in &need_id {
            let after = if ix > 0 { Some(out[ix - 1].id) } else { None };
            cs.inserted.push((out[ix].id, after));
        }

        let last_id = out.last().map(|b| b.id);
        let touched_last = last_id
            .map(|l| cs.changed.contains(&l) || need_id.last().map(|&ix| out[ix].id == l).unwrap_or(false))
            .unwrap_or(false)
            || (out.is_empty() && !old.is_empty());
        out.shrink_to_fit();
        self.blocks = out;
        self.src = src;
        self.refs_cache = Default::default();
        self.fp = fp;
        if !cs.is_empty() {
            self.version += 1;
        }
        self.removed_unseen = self.removed_unseen.saturating_add(cs.removed.len() as u32);
        cs.version = self.version;
        cs.tail = touched_last && !cs.is_empty();
        let (d, t) = self.progress_total();
        cs.done = d;
        cs.total = t;
        cs.unseen = self.unseen();
        cs.removed_unseen = self.removed_unseen;
        cs
    }

    // ---- reading ------------------------------------------------------------

    pub fn resolve(&self, a: Anchor) -> Result<usize> {
        if self.blocks.is_empty() {
            return Ok(0);
        }
        Ok(match a {
            Anchor::Top => 0,
            Anchor::Tail => self.blocks.len() - 1,
            Anchor::Id(id) => self.find(id).ok_or(Error::BadAnchor)?,
            Anchor::Offset(o) => self.block_at_offset(o).unwrap_or(0),
            Anchor::Index(i) => i.min(self.blocks.len() - 1),
            Anchor::Slug(h) => self
                .heading_slugs()
                .into_iter()
                .find(|(_, s)| xxh3_64(s.as_bytes()) == h)
                .map(|(i, _)| i)
                .ok_or(Error::BadAnchor)?,
        })
    }

    /// Every heading's row and slug, duplicates numbered as GitHub does.
    pub fn heading_slugs(&self) -> Vec<(usize, String)> {
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut out = Vec::new();
        for (i, b) in self.blocks.iter().enumerate() {
            if b.kind() != Kind::Heading {
                continue;
            }
            let base = slugify(&self.heading_text(b));
            let n = seen.entry(base.clone()).or_insert(0);
            let slug = if *n == 0 { base.clone() } else { format!("{base}-{n}") };
            *n += 1;
            out.push((i, slug));
        }
        out
    }

    /// The blocks around an anchor: at most `before` above and `after` below,
    /// within `max_bytes` of source (the anchor block is always included).
    pub fn window_range(&self, a: Anchor, before: usize, after: usize, max_bytes: usize) -> Result<WindowRange> {
        let n = self.blocks.len();
        if n == 0 {
            return Ok(WindowRange { start: 0, end: 0, anchor: 0 });
        }
        let at = self.resolve(a)?;
        let mut used = self.blocks[at].len as usize;
        let mut end = at + 1;
        let mut start = at;
        let after_budget = max_bytes.saturating_mul(3) / 4;
        while end < n && end - at - 1 < after {
            let l = self.blocks[end].len as usize;
            if used + l > after_budget {
                break;
            }
            used += l;
            end += 1;
        }
        while start > 0 && at - start < before {
            let l = self.blocks[start - 1].len as usize;
            if used + l > max_bytes {
                break;
            }
            used += l;
            start -= 1;
        }
        while end < n && end - at - 1 < after {
            let l = self.blocks[end].len as usize;
            if used + l > max_bytes {
                break;
            }
            used += l;
            end += 1;
        }
        Ok(WindowRange { start, end, anchor: at })
    }

    /// The row after the last block of the section heading `h` opens (the next
    /// heading of the same or a higher level, or the end).
    pub fn section_end(&self, h: usize) -> usize {
        let n = self.blocks.len();
        if h >= n || self.blocks[h].kind() != Kind::Heading {
            return (h + 1).min(n);
        }
        let level = self.blocks[h].level;
        let mut e = h + 1;
        while e < n && !(self.blocks[e].kind() == Kind::Heading && self.blocks[e].level <= level) {
            e += 1;
        }
        e
    }

    /// Like `window_range`, with the sections of the `folds` headings skipped:
    /// the rows drawn, the anchor row, and each fold applied as (heading row,
    /// blocks hidden). A fold whose section holds the anchor is not applied (a
    /// jump into a folded section unfolds it).
    pub fn window_rows(&self, a: Anchor, before: usize, after: usize, max_bytes: usize, folds: &[u32]) -> Result<WindowRows> {
        let n = self.blocks.len();
        if n == 0 {
            return Ok((Vec::new(), 0, Vec::new()));
        }
        let at = self.resolve(a)?;
        let mut skips: Vec<std::ops::Range<usize>> = Vec::new();
        let mut applied: Vec<(usize, usize)> = Vec::new();
        for &id in folds {
            if let Some(h) = self.find(id) {
                let r = h + 1..self.section_end(h);
                if !r.is_empty() && !r.contains(&at) {
                    applied.push((h, r.len()));
                    skips.push(r);
                }
            }
        }
        let skip_of = |row: usize| skips.iter().filter(|r| r.contains(&row)).map(|r| (r.start, r.end)).fold(None, |acc: Option<(usize, usize)>, (s, e)| Some(match acc { Some((a, b)) => (a.min(s), b.max(e)), None => (s, e) }));
        let mut rows = vec![at];
        let mut used = self.blocks[at].len as usize;
        let after_budget = max_bytes.saturating_mul(3) / 4;
        let walk_after = |rows: &mut Vec<usize>, used: &mut usize, budget: usize| {
            let mut row = rows.last().map(|r| r + 1).unwrap_or(at + 1);
            let mut count = rows.iter().filter(|&&r| r > at).count();
            while row < n && count < after {
                if let Some((_, e)) = skip_of(row) {
                    row = e;
                    continue;
                }
                let l = self.blocks[row].len as usize;
                if *used + l > budget {
                    break;
                }
                *used += l;
                rows.push(row);
                count += 1;
                row += 1;
            }
        };
        walk_after(&mut rows, &mut used, after_budget);
        let mut head: Vec<usize> = Vec::new();
        let mut row = at;
        while row > 0 && head.len() < before {
            let r = row - 1;
            if let Some((s, _)) = skip_of(r) {
                row = s;
                continue;
            }
            let l = self.blocks[r].len as usize;
            if used + l > max_bytes {
                break;
            }
            used += l;
            head.push(r);
            row = r;
        }
        walk_after(&mut rows, &mut used, max_bytes);
        head.reverse();
        head.extend(rows);
        applied.sort_unstable();
        Ok((head, at, applied))
    }

    /// Source text of blocks [start, end), with the blank lines between them.
    pub fn slice_text(&self, start: usize, end: usize) -> String {
        if start >= end {
            return String::new();
        }
        let a = self.blocks[start].offset as usize;
        let b = self.blocks[end - 1].end();
        String::from_utf8_lossy(&self.src[a..b]).into_owned()
    }

    fn ref_table(&self) -> &[(String, u32, std::ops::Range<usize>)] {
        self.refs_cache.get_or_init(|| {
            let mut v = Vec::new();
            for (i, b) in self.blocks.iter().enumerate() {
                if b.flags & F_HAS_REFS == 0 {
                    continue;
                }
                let base = b.offset as usize;
                for (label, r) in scan::ref_labels(self.block_bytes(b)) {
                    v.push((label, i as u32, base + r.start..base + r.end));
                }
            }
            v.shrink_to_fit();
            v
        })
    }

    /// Link reference definitions whose labels `text` uses, as
    /// (label, definition text, block index), from anywhere in the document.
    pub fn ref_defs(&self, text: &str) -> Vec<(String, String, usize)> {
        let table = self.ref_table();
        if table.is_empty() {
            return Vec::new();
        }
        let wanted = bracket_labels(text);
        if wanted.is_empty() {
            return Vec::new();
        }
        table
            .iter()
            .filter(|(l, _, _)| wanted.contains(l))
            .map(|(l, i, r)| (l.clone(), String::from_utf8_lossy(&self.src[r.clone()]).into_owned(), *i as usize))
            .collect()
    }

    /// Definitions outside [start, end) that `text` uses, ready to append.
    pub fn refs_for(&self, text: &str, start: usize, end: usize) -> String {
        let mut out = String::new();
        for (_, def, i) in self.ref_defs(text) {
            if i < start || i >= end {
                out.push_str(&def);
                out.push('\n');
            }
        }
        out
    }

    pub fn heading_text(&self, b: &Block) -> String {
        scan::heading_text(self.block_bytes(b), b.flags & F_SETEXT != 0)
    }

    /// The heading as a reader sees it: inline markup, escapes and entities
    /// resolved (`` `gloss web` *now* `` → `gloss web now`). Slugs keep using
    /// the source text, so existing anchors do not move.
    pub fn heading_plain(&self, b: &Block) -> String {
        scan::inline_plain(&self.heading_text(b))
    }

    /// Headings up to `depth`, each with its section's task roll-up.
    pub fn outline(&self, depth: u8) -> Vec<Heading> {
        let mut out: Vec<Heading> = Vec::new();
        let mut stack: Vec<usize> = Vec::new(); // indexes into `out` (all levels)
        let mut all: Vec<Heading> = Vec::new();
        for (i, b) in self.blocks.iter().enumerate() {
            if b.kind() == Kind::Heading {
                while let Some(&top) = stack.last() {
                    if all[top].level >= b.level {
                        stack.pop();
                    } else {
                        break;
                    }
                }
                all.push(Heading { id: b.id, index: i, level: b.level, text: self.heading_plain(b), done: 0, total: 0 });
                stack.push(all.len() - 1);
            } else if b.flags & F_HAS_TASKS != 0 {
                let (d, t) = self.tasks_of(b);
                for &h in &stack {
                    all[h].done += d;
                    all[h].total += t;
                }
            }
        }
        for h in all {
            if h.level <= depth {
                out.push(h);
            }
        }
        out
    }

    /// Front-matter keys Gloss recognises.
    pub fn front_matter(&self) -> Vec<(String, String)> {
        let Some(b) = self.blocks.first() else { return Vec::new() };
        if b.kind() != Kind::FrontMatter {
            return Vec::new();
        }
        let text = String::from_utf8_lossy(self.block_bytes(b)).into_owned();
        let mut out = Vec::new();
        for line in text.lines().skip(1) {
            if let Some((k, v)) = line.split_once(':') {
                let k = k.trim();
                if ["title", "status", "owner", "updated", "progress"].contains(&k) {
                    let v = v.trim().trim_matches('"').trim_matches('\'').to_string();
                    if !v.is_empty() {
                        out.push((k.to_string(), v));
                    }
                }
            }
        }
        out
    }

    pub fn title(&self) -> Option<String> {
        if let Some((_, t)) = self.front_matter().into_iter().find(|(k, _)| k == "title") {
            return Some(t);
        }
        self.blocks.iter().find(|b| b.kind() == Kind::Heading && b.level == 1).map(|b| self.heading_plain(b))
    }

    /// Hits as (block index, byte offset within the block). Case-insensitive
    /// for ASCII queries. Searches at most 256 MiB from `from`; returns the
    /// offset to continue at when it stopped early.
    pub fn search(&self, query: &str, limit: usize, from: usize) -> (Vec<(usize, usize)>, Option<usize>) {
        let q = query.as_bytes();
        let s: &[u8] = &self.src;
        let mut hits = Vec::new();
        if q.is_empty() || from >= s.len() {
            return (hits, None);
        }
        let stop = (from + (256 << 20)).min(s.len());
        let ci = query.is_ascii() && q.iter().any(|c| c.is_ascii_alphabetic());
        let mut pos = from;
        while pos < stop && hits.len() < limit {
            let found = if ci {
                find_ci(&s[pos..stop.min(s.len())], q)
            } else {
                memchr::memmem::find(&s[pos..stop], q)
            };
            let Some(i) = found else { break };
            let at = pos + i;
            if let Some(bi) = self.block_at_offset(at) {
                // A match in the blank gap before the first block, or after a
                // block's end, is reported at the nearest edge of that block.
                let b = &self.blocks[bi];
                hits.push((bi, at.saturating_sub(b.offset as usize).min(b.len as usize)));
            }
            pos = at + q.len().max(1);
        }
        let cont = if hits.len() >= limit || (stop < s.len() && pos < s.len()) { Some(pos) } else { None };
        (hits, cont)
    }

    // ---- seen ---------------------------------------------------------------

    /// Marks blocks seen (all when `ids` is None). Returns how many remain unseen.
    pub fn mark_seen(&mut self, ids: Option<&[u32]>) -> usize {
        match ids {
            None => {
                self.blocks.iter_mut().for_each(|b| b.flags |= F_SEEN);
                self.removed_unseen = 0;
            }
            Some(ids) => {
                let set: HashSet<u32> = ids.iter().copied().collect();
                for b in &mut self.blocks {
                    if set.contains(&b.id) {
                        b.flags |= F_SEEN;
                    }
                }
            }
        }
        let _ = self.save_seen();
        self.unseen()
    }

    fn save_seen(&mut self) -> std::io::Result<()> {
        if !self.opts.seen_store {
            return Ok(());
        }
        let mut hashes: Vec<u64> = self.blocks.iter().filter(|b| b.is_seen()).map(|b| b.hash).collect();
        hashes.sort_unstable();
        hashes.dedup();
        let mut current: Vec<u64> = self.blocks.iter().map(|b| b.hash).collect();
        current.sort_unstable();
        current.dedup();
        let merged = seen::save(&self.real, &hashes, &current)?;
        self.seen_mtime = seen::modified(&self.real);
        // Adopt what other processes marked (merged in by the save).
        for b in &mut self.blocks {
            if !b.is_seen() && merged.binary_search(&b.hash).is_ok() {
                b.flags |= F_SEEN;
            }
        }
        Ok(())
    }

    /// Picks up marks another process (the Mac app, the daemon) recorded since
    /// this one last looked. Only ever marks seen. Returns true when any
    /// block changed state. One stat when nothing changed.
    pub fn sync_seen(&mut self) -> bool {
        if !self.opts.seen_store {
            return false;
        }
        let m = seen::modified(&self.real);
        if m.is_none() || m == self.seen_mtime {
            return false;
        }
        self.seen_mtime = m;
        let Some(set) = seen::load(&self.real) else { return false };
        let mut any = false;
        for b in &mut self.blocks {
            if !b.is_seen() && set.binary_search(&b.hash).is_ok() {
                b.flags |= F_SEEN;
                any = true;
            }
        }
        any
    }

    pub fn removed_unseen(&self) -> u32 {
        self.removed_unseen
    }

    // ---- writes ---------------------------------------------------------------

    fn check_writable(&self, expect_version: u64) -> Result<()> {
        if expect_version != self.version {
            return Err(Error::Version);
        }
        if Fingerprint::stat(&self.real)? != self.fp {
            return Err(Error::Version);
        }
        let meta = fs::symlink_metadata(&self.path)?;
        if meta.file_type().is_symlink() {
            return Err(Error::Symlink);
        }
        Ok(())
    }

    /// Byte offset of the mark inside the brackets of task `item` of block `id`.
    pub fn task_mark_offset(&self, id: u32, item: usize) -> Result<(usize, bool)> {
        let bi = self.find(id).ok_or(Error::NoTask)?;
        let b = self.blocks[bi];
        let base = b.offset as usize;
        let bytes = self.block_bytes(&b);
        // The parser's offsets are only byte-exact on valid UTF-8 (lossy
        // decoding changes lengths); otherwise locate marks on raw bytes.
        let marks = if std::str::from_utf8(bytes).is_ok() {
            crate::render::task_marks(bytes)
        } else {
            raw_task_marks(bytes)
        };
        let (rel, done) = *marks.get(item).ok_or(Error::NoTask)?;
        Ok((base + rel, done))
    }

    pub fn toggle_task(&mut self, id: u32, item: usize, done: bool, expect_version: u64) -> Result<ChangeSet> {
        self.check_writable(expect_version)?;
        let (off, _) = self.task_mark_offset(id, item)?;
        let mut bytes = fs::read(&self.real)?;
        if bytes.len() != self.src.len() || bytes[..] != self.src[..] {
            return Err(Error::Version);
        }
        // Patch only a byte that is provably a task mark.
        if off == 0 || off + 1 >= bytes.len() || bytes[off - 1] != b'[' || bytes[off + 1] != b']' || !matches!(bytes[off], b' ' | b'x' | b'X') {
            return Err(Error::Protocol("task mark not found at its offset".into()));
        }
        bytes[off] = if done { b'x' } else { b' ' };
        self.write_atomic(&bytes)?;
        let cs = self.refresh()?.unwrap_or_else(|| self.empty_changeset());
        Ok(self.own_write_seen(cs))
    }

    pub fn set_status(&mut self, key: &str, value: &str, expect_version: u64) -> Result<ChangeSet> {
        if !["status", "owner", "updated", "progress"].contains(&key) {
            return Err(Error::Protocol(format!("key {key} is not writable")));
        }
        if value.contains('\n') || value.contains('\r') || value.len() > 200 {
            return Err(Error::Protocol("value must be one short line".into()));
        }
        self.check_writable(expect_version)?;
        let cur = fs::read(&self.real)?;
        if cur.len() != self.src.len() || cur[..] != self.src[..] {
            return Err(Error::Version);
        }
        // Bytes in, bytes out: the file is never re-encoded (invalid UTF-8
        // stays as it was) and its line endings are kept.
        let crlf = cur.windows(2).position(|w| w == b"\r\n").map(|p| !cur[..p].contains(&b'\n')).unwrap_or(false);
        let eol: &[u8] = if crlf { b"\r\n" } else { b"\n" };
        let line = format!("{key}: {value}").into_bytes();
        let new_text: Vec<u8> = match self.blocks.first().filter(|b| b.kind() == Kind::FrontMatter) {
            Some(b) => {
                let fm = &cur[b.range()];
                let mut lines: Vec<Vec<u8>> = fm.split(|&c| c == b'\n').map(|l| l.to_vec()).collect();
                let close = lines.len() - 1;
                let pos = lines.iter().position(|l| {
                    let l = l.strip_suffix(b"\r").unwrap_or(l);
                    l.iter().position(|&c| c == b':').map(|i| l[..i].trim_ascii() == key.as_bytes()).unwrap_or(false)
                });
                match pos {
                    Some(i) => {
                        let cr = lines[i].ends_with(b"\r");
                        let mut nl = line.clone();
                        if cr {
                            nl.push(b'\r');
                        }
                        lines[i] = nl;
                    }
                    None => {
                        let mut nl = line.clone();
                        if crlf {
                            nl.push(b'\r');
                        }
                        lines.insert(close, nl);
                    }
                }
                let mut out = cur[..b.offset as usize].to_vec();
                out.extend_from_slice(&lines.join(&b'\n'));
                out.extend_from_slice(&cur[b.end()..]);
                out
            }
            None => {
                let mut out = b"---".to_vec();
                out.extend_from_slice(eol);
                out.extend_from_slice(&line);
                out.extend_from_slice(eol);
                out.extend_from_slice(b"---");
                out.extend_from_slice(eol);
                out.extend_from_slice(eol);
                out.extend_from_slice(&cur);
                out
            }
        };
        self.write_atomic(&new_text)?;
        let cs = self.refresh()?.unwrap_or_else(|| self.empty_changeset());
        Ok(self.own_write_seen(cs))
    }

    /// What the reader wrote themselves carries no change mark.
    /// Edits the document's source (SPECIFICATION §4.6): replaces a block
    /// (empty text deletes it, with its separating blank line), or inserts new
    /// blocks after one, or at the top after any front matter. Same guarantees
    /// as every write: version and fingerprint checked, symbolic links refused,
    /// bytes spliced (the rest of the file, invalid UTF-8 included, is kept),
    /// the file's line endings used, and the fingerprint re-checked just before
    /// the rename, so an agent's write that lands meanwhile is never lost.
    pub fn edit(&mut self, at: EditAt, text: &str, expect_version: u64) -> Result<ChangeSet> {
        if text.len() > MAX_EDIT {
            return Err(Error::Protocol("the new text is over 4 MB".into()));
        }
        self.check_writable(expect_version)?;
        let cur = fs::read(&self.real)?;
        if cur.len() != self.src.len() || cur[..] != self.src[..] {
            return Err(Error::Version);
        }
        let crlf = cur.windows(2).position(|w| w == b"\r\n").map(|p| !cur[..p].contains(&b'\n')).unwrap_or(false);
        let eol: &[u8] = if crlf { b"\r\n" } else { b"\n" };
        // The new text: no blank lines at its ends, its line endings the file's.
        // Text that is only whitespace counts as empty: it deletes.
        let body = if text.trim().is_empty() { "" } else { text.trim_start_matches(['\n', '\r']).trim_end_matches(['\n', '\r']) };
        let mut new = Vec::with_capacity(body.len() + 16);
        for (i, line) in body.split('\n').enumerate() {
            if i > 0 {
                new.extend_from_slice(eol);
            }
            new.extend_from_slice(line.strip_suffix('\r').unwrap_or(line).as_bytes());
        }
        let gap = [eol, eol].concat();
        let (start, end, insert): (usize, usize, Vec<u8>) = match at {
            EditAt::Block(id) => {
                let bi = self.find(id).ok_or(Error::BadAnchor)?;
                let b = self.blocks[bi];
                if !new.is_empty() {
                    (b.offset as usize, b.end(), new)
                } else if let Some(next) = self.blocks.get(bi + 1) {
                    (b.offset as usize, next.offset as usize, Vec::new())
                } else if bi > 0 {
                    (self.blocks[bi - 1].end(), b.end(), Vec::new())
                } else {
                    (b.offset as usize, b.end(), Vec::new())
                }
            }
            EditAt::After(id) => {
                if new.is_empty() {
                    return Err(Error::Protocol("nothing to insert".into()));
                }
                let b = self.blocks[self.find(id).ok_or(Error::BadAnchor)?];
                (b.end(), b.end(), [gap.clone(), new].concat())
            }
            EditAt::Top => {
                if new.is_empty() {
                    return Err(Error::Protocol("nothing to insert".into()));
                }
                match self.blocks.first() {
                    Some(fm) if fm.kind() == Kind::FrontMatter => (fm.end(), fm.end(), [gap.clone(), new].concat()),
                    Some(first) => (first.offset as usize, first.offset as usize, [new, gap.clone()].concat()),
                    None => (0, cur.len(), [new, eol.to_vec()].concat()),
                }
            }
        };
        let mut out = Vec::with_capacity(cur.len() - (end - start) + insert.len());
        out.extend_from_slice(&cur[..start]);
        out.extend_from_slice(&insert);
        out.extend_from_slice(&cur[end..]);
        self.write_atomic(&out)?;
        let cs = self.refresh()?.unwrap_or_else(|| self.empty_changeset());
        Ok(self.own_write_seen(cs))
    }

    fn own_write_seen(&mut self, mut cs: ChangeSet) -> ChangeSet {
        let mut ids: Vec<u32> = cs.changed.clone();
        ids.extend(cs.inserted.iter().map(|x| x.0));
        if !ids.is_empty() {
            cs.unseen = self.mark_seen(Some(&ids));
        }
        cs
    }

    fn empty_changeset(&self) -> ChangeSet {
        let (d, t) = self.progress_total();
        ChangeSet { version: self.version, done: d, total: t, unseen: self.unseen(), ..Default::default() }
    }

    fn write_atomic(&self, bytes: &[u8]) -> Result<()> {
        let dir = self.path.parent().ok_or(Error::NotFound)?;
        let name = self.path.file_name().ok_or(Error::NotFound)?.to_string_lossy().into_owned();
        let tmp = dir.join(format!(".{name}.gloss-{}.tmp", std::process::id()));
        let perms = fs::metadata(&self.real)?.permissions();
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(bytes)?;
            f.sync_all()?;
        }
        fs::set_permissions(&tmp, perms)?;
        // Last check before replacing: a write that landed since the version
        // check (an agent's Edit) must not be overwritten.
        if Fingerprint::stat(&self.real).ok() != Some(self.fp) {
            let _ = fs::remove_file(&tmp);
            return Err(Error::Version);
        }
        if let Err(e) = fs::rename(&tmp, &self.path) {
            let _ = fs::remove_file(&tmp);
            return Err(e.into());
        }
        Ok(())
    }
}

/// Task marks found on raw bytes, line by line (for blocks that are not
/// valid UTF-8): (offset of the mark within the block, checked).
fn raw_task_marks(block: &[u8]) -> Vec<(usize, bool)> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < block.len() {
        let end = memchr::memchr(b'\n', &block[pos..]).map(|i| pos + i).unwrap_or(block.len());
        if let Some((done, off)) = scan::task_on_line(block, pos, end) {
            out.push((off, done));
        }
        pos = end + 1;
    }
    out
}

fn find_ci(hay: &[u8], q: &[u8]) -> Option<usize> {
    let f = q[0];
    let (a, b) = (f.to_ascii_lowercase(), f.to_ascii_uppercase());
    let mut pos = 0;
    while pos + q.len() <= hay.len() {
        let i = memchr::memchr2(a, b, &hay[pos..=hay.len() - q.len()])?;
        let at = pos + i;
        if hay[at..at + q.len()].eq_ignore_ascii_case(q) {
            return Some(at);
        }
        pos = at + 1;
    }
    None
}

/// Labels written in brackets in `text` (`[x]`, `[t][x]`), normalized.
pub fn bracket_labels(text: &str) -> HashSet<String> {
    let b = text.as_bytes();
    let mut out = HashSet::new();
    let mut i = 0;
    while let Some(o) = memchr::memchr(b'[', &b[i..]) {
        let s = i + o + 1;
        match memchr::memchr(b']', &b[s..]) {
            Some(e) if e > 0 && e < 1000 => {
                out.insert(scan::normalize_label(&b[s..s + e]));
                i = s;
            }
            _ => i = s,
        }
        if i >= b.len() {
            break;
        }
    }
    out
}

/// Makes every id in `blocks` unique, bumping later duplicates (document order).
fn dedupe_ids(blocks: &mut [Block], _skip: &[usize]) {
    let mut seen: HashSet<u32> = HashSet::with_capacity(blocks.len());
    for b in blocks.iter_mut() {
        while !seen.insert(b.id) {
            b.id = b.id.wrapping_add(1).max(1);
        }
    }
}

fn assign_new_ids(out: &mut [Block], need: &[usize]) {
    if need.is_empty() {
        return;
    }
    let is_new: HashSet<usize> = need.iter().copied().collect();
    if need.len() <= 16 {
        for &ix in need {
            loop {
                let id = out[ix].id;
                let clash = out.iter().enumerate().any(|(k, b)| k != ix && b.id == id && (!is_new.contains(&k) || k < ix));
                if !clash {
                    break;
                }
                out[ix].id = id.wrapping_add(1).max(1);
            }
        }
    } else {
        let mut taken: HashSet<u32> =
            out.iter().enumerate().filter(|(k, _)| !is_new.contains(k)).map(|(_, b)| b.id).collect();
        for &ix in need {
            while !taken.insert(out[ix].id) {
                out[ix].id = out[ix].id.wrapping_add(1).max(1);
            }
        }
    }
}

/// A full scan of `src` (what an index built from scratch holds).
pub fn scan_blocks(src: &[u8]) -> Vec<Block> {
    let mut v = Vec::new();
    scan::scan(src, 0, |s| {
        v.push(to_block(&s, src));
        true
    });
    v
}
