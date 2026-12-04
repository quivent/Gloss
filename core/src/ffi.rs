//! C ABI (SPECIFICATION §6.2). Every entry point catches panics; nothing
//! unwinds across the boundary. Returned strings are borrowed from the
//! handle and stay valid until the next call on the same handle.

use crate::api::{self, WindowArgs};
use crate::doc::{Anchor, Doc};
use crate::error::Error;
use std::ffi::{c_char, CStr};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

pub const LECTERN_OK: i32 = 0;
pub const LECTERN_E_INTERNAL: i32 = -1;
pub const LECTERN_OPS: u32 = 1;
pub const LECTERN_SKIP_FRONT_MATTER: u32 = 2;
/// Leave `markdown` and `refs` out of the window JSON (images stay with ops).
pub const LECTERN_NO_TEXT: u32 = 4;

/// Per-block metadata for native layout (estimating row heights, mapping
/// rows to ids) without fetching text.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LecternBlockInfo {
    pub id: u32,
    pub len: u32,
    pub kind: u8,
    pub level: u8,
    pub changed: u8,
    pub tasks_done: u8,
    pub tasks_total: u32,
    /// 1 for a continuation chunk of an oversized block (decision 0008).
    pub cont: u8,
    pub _pad: [u8; 3],
}

pub struct LecternDoc {
    doc: Doc,
    out: Vec<u8>,
}

#[repr(C)]
pub struct LecternStr {
    pub ptr: *const u8,
    pub len: usize,
}

fn code(e: &Error) -> i32 {
    e.code() as i32
}

fn guard<F: FnOnce() -> i32>(f: F) -> i32 {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(LECTERN_E_INTERNAL)
}

/// # Safety
/// `out` must be valid for writes when non-null.
unsafe fn put(out: *mut LecternStr, bytes: &[u8]) {
    if !out.is_null() {
        // SAFETY: caller guarantees `out` points to writable LecternStr.
        unsafe {
            (*out).ptr = bytes.as_ptr();
            (*out).len = bytes.len();
        }
    }
}

/// # Safety
/// `path` must be a NUL-terminated string; `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn lectern_open(path: *const c_char, out: *mut *mut LecternDoc) -> i32 {
    guard(|| {
        if path.is_null() || out.is_null() {
            return code(&Error::Protocol("null argument".into()));
        }
        // SAFETY: checked non-null; caller passes a NUL-terminated string.
        let p = unsafe { CStr::from_ptr(path) };
        let Ok(s) = p.to_str() else { return code(&Error::NotUtf8Path) };
        match Doc::open(Path::new(s)) {
            Ok(doc) => {
                let h = Box::new(LecternDoc { doc, out: Vec::new() });
                // SAFETY: checked non-null.
                unsafe { *out = Box::into_raw(h) };
                LECTERN_OK
            }
            Err(e) => code(&e),
        }
    })
}

/// # Safety
/// `d` must come from `lectern_open` and not be closed.
#[no_mangle]
pub unsafe extern "C" fn lectern_close(d: *mut LecternDoc) {
    if !d.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: `d` was created by Box::into_raw in lectern_open.
            drop(unsafe { Box::from_raw(d) });
        }));
    }
}

/// Runs `f` on the handle and stores its JSON output in the handle.
unsafe fn with_json(d: *mut LecternDoc, out: *mut LecternStr, f: impl FnOnce(&mut Doc) -> Result<Option<serde_json::Value>, Error>) -> i32 {
    guard(|| {
        if d.is_null() {
            return code(&Error::Protocol("null handle".into()));
        }
        // SAFETY: non-null handle from lectern_open, used by one thread at a time.
        let h = unsafe { &mut *d };
        match f(&mut h.doc) {
            Ok(v) => {
                h.out = match v {
                    Some(v) => serde_json::to_vec(&v).unwrap_or_default(),
                    None => Vec::new(),
                };
                // SAFETY: out validity is the caller's contract.
                unsafe { put(out, &h.out) };
                LECTERN_OK
            }
            Err(e) => code(&e),
        }
    })
}

/// # Safety
/// Valid handle; `out` valid or null.
#[no_mangle]
pub unsafe extern "C" fn lectern_refresh(d: *mut LecternDoc, out: *mut LecternStr) -> i32 {
    // SAFETY: forwarded contract.
    unsafe { with_json(d, out, |doc| Ok(doc.refresh()?.map(|cs| api::changeset_with_meta(0, &cs, doc)))) }
}

/// # Safety
/// Valid handle.
#[no_mangle]
pub unsafe extern "C" fn lectern_block_count(d: *const LecternDoc) -> usize {
    if d.is_null() {
        return 0;
    }
    // SAFETY: non-null handle from lectern_open.
    catch_unwind(AssertUnwindSafe(|| unsafe { (*d).doc.blocks().len() })).unwrap_or(0)
}

/// # Safety
/// Valid handle; `anchor` NUL-terminated or null (top); `out` valid.
#[no_mangle]
pub unsafe extern "C" fn lectern_window(
    d: *mut LecternDoc,
    anchor: *const c_char,
    before: u32,
    after: u32,
    max_bytes: u32,
    flags: u32,
    out: *mut LecternStr,
) -> i32 {
    let a = if anchor.is_null() {
        Ok(Anchor::Top)
    } else {
        // SAFETY: caller passes a NUL-terminated string.
        match unsafe { CStr::from_ptr(anchor) }.to_str() {
            Ok(s) => Anchor::parse(s),
            Err(_) => Err(Error::BadAnchor),
        }
    };
    // SAFETY: forwarded contract.
    unsafe {
        with_json(d, out, move |doc| {
            let args = WindowArgs {
                anchor: a?,
                before: before as usize,
                after: after as usize,
                max_bytes: if max_bytes == 0 { 60_000 } else { max_bytes as usize },
                ops: flags & LECTERN_OPS != 0,
                skip_front_matter: flags & LECTERN_SKIP_FRONT_MATTER != 0,
                no_text: flags & LECTERN_NO_TEXT != 0,
                file_links: false,
                fold: Vec::new(),
            };
            Ok(Some(api::window(doc, &args)?))
        })
    }
}

/// # Safety
/// Valid handle; `out` valid. The bytes are borrowed from the snapshot.
#[no_mangle]
pub unsafe extern "C" fn lectern_block_source(d: *const LecternDoc, id: u32, out: *mut LecternStr) -> i32 {
    guard(|| {
        if d.is_null() {
            return code(&Error::Protocol("null handle".into()));
        }
        // SAFETY: non-null handle.
        let doc = unsafe { &(*d).doc };
        match doc.find(id) {
            Some(i) => {
                let b = doc.blocks()[i];
                // SAFETY: out validity is the caller's contract.
                unsafe { put(out, doc.block_bytes(&b)) };
                LECTERN_OK
            }
            None => code(&Error::BadAnchor),
        }
    })
}

/// # Safety
/// Valid handle; `out` valid.
#[no_mangle]
pub unsafe extern "C" fn lectern_summary(d: *mut LecternDoc, out: *mut LecternStr) -> i32 {
    // SAFETY: forwarded contract.
    unsafe { with_json(d, out, |doc| Ok(Some(api::summary(0, doc)))) }
}

/// # Safety
/// Valid handle; `out` valid.
#[no_mangle]
pub unsafe extern "C" fn lectern_outline(d: *mut LecternDoc, depth: u32, out: *mut LecternStr) -> i32 {
    // SAFETY: forwarded contract.
    unsafe { with_json(d, out, |doc| Ok(Some(api::outline(doc, depth.min(6) as u8)))) }
}

/// # Safety
/// Valid handle; `out` valid.
#[no_mangle]
pub unsafe extern "C" fn lectern_progress(d: *mut LecternDoc, out: *mut LecternStr) -> i32 {
    // SAFETY: forwarded contract.
    unsafe { with_json(d, out, |doc| Ok(Some(api::progress(doc)))) }
}

/// # Safety
/// Valid handle; `query` NUL-terminated; `out` valid.
#[no_mangle]
pub unsafe extern "C" fn lectern_search(d: *mut LecternDoc, query: *const c_char, limit: u32, out: *mut LecternStr) -> i32 {
    if query.is_null() {
        return code(&Error::Protocol("null query".into()));
    }
    // SAFETY: caller passes a NUL-terminated string.
    let q = unsafe { CStr::from_ptr(query) }.to_string_lossy().into_owned();
    // SAFETY: forwarded contract.
    unsafe { with_json(d, out, move |doc| Ok(Some(api::search(doc, &q, limit.max(1) as usize, 0)))) }
}

/// # Safety
/// Valid handle; `out` valid or null.
#[no_mangle]
pub unsafe extern "C" fn lectern_toggle_task(d: *mut LecternDoc, id: u32, item: u32, done: bool, expect_version: u64, out: *mut LecternStr) -> i32 {
    // SAFETY: forwarded contract.
    unsafe { with_json(d, out, |doc| { let cs = doc.toggle_task(id, item as usize, done, expect_version)?; Ok(Some(api::changeset_with_meta(0, &cs, doc))) }) }
}

/// Marks blocks seen: `ids` points to `n` block ids; null marks all.
/// # Safety
/// Valid handle; `ids` valid for `n` reads when non-null.
#[no_mangle]
pub unsafe extern "C" fn lectern_seen(d: *mut LecternDoc, ids: *const u32, n: usize) -> i64 {
    if d.is_null() {
        return LECTERN_E_INTERNAL as i64;
    }
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: non-null handle; ids valid for n when non-null.
        let h = unsafe { &mut *d };
        let list = if ids.is_null() { None } else { Some(unsafe { std::slice::from_raw_parts(ids, n) }) };
        h.doc.mark_seen(list) as i64
    }))
    .unwrap_or(LECTERN_E_INTERNAL as i64)
}

/// Picks up seen marks other processes recorded. Returns the number of
/// blocks still unseen when anything changed, -1 when nothing did.
/// # Safety
/// Valid handle.
#[no_mangle]
pub unsafe extern "C" fn lectern_sync_seen(d: *mut LecternDoc) -> i64 {
    if d.is_null() {
        return -1;
    }
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: non-null handle from lectern_open, one thread at a time.
        let h = unsafe { &mut *d };
        if h.doc.sync_seen() { h.doc.unseen() as i64 } else { -1 }
    }))
    .unwrap_or(-1)
}

/// # Safety
/// Valid handle.
#[no_mangle]
pub unsafe extern "C" fn lectern_version(d: *const LecternDoc) -> u64 {
    if d.is_null() {
        return 0;
    }
    // SAFETY: non-null handle.
    catch_unwind(AssertUnwindSafe(|| unsafe { (*d).doc.version() })).unwrap_or(0)
}

/// Copies metadata of blocks [start, start+cap) into `out`; returns how many.
/// # Safety
/// Valid handle; `out` valid for `cap` writes.
#[no_mangle]
pub unsafe extern "C" fn lectern_blocks(d: *const LecternDoc, start: usize, out: *mut LecternBlockInfo, cap: usize) -> usize {
    if d.is_null() || out.is_null() {
        return 0;
    }
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: non-null handle; `out` valid for `cap` elements (caller contract).
        let doc = unsafe { &(*d).doc };
        let dst = unsafe { std::slice::from_raw_parts_mut(out, cap) };
        let src = doc.blocks();
        let n = src.len().saturating_sub(start).min(cap);
        for k in 0..n {
            let b = &src[start + k];
            let (dn, tt) = doc.tasks_of(b);
            dst[k] = LecternBlockInfo {
                id: b.id,
                len: b.len,
                kind: b.kind,
                level: b.level,
                changed: (!b.is_seen()) as u8,
                tasks_done: dn.min(255) as u8,
                tasks_total: tt,
                cont: (b.flags & crate::scan::F_CONT != 0) as u8,
                _pad: [0; 3],
            };
        }
        n
    }))
    .unwrap_or(0)
}

/// Resolves an anchor (`top`, `tail`, `b-<id>`, `h:<slug>`, `#<slug>`,
/// `o:<offset>`, `i:<row>`) to a row; -1 when it names nothing.
/// # Safety
/// Valid handle; `anchor` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn lectern_resolve(d: *const LecternDoc, anchor: *const c_char) -> i64 {
    if d.is_null() || anchor.is_null() {
        return -1;
    }
    // SAFETY: caller passes a NUL-terminated string.
    let Ok(s) = (unsafe { CStr::from_ptr(anchor) }).to_str() else { return -1 };
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: non-null handle.
        let doc = unsafe { &(*d).doc };
        match Anchor::parse(s).and_then(|a| doc.resolve(a)) {
            Ok(r) if !doc.blocks().is_empty() => r as i64,
            _ => -1,
        }
    }))
    .unwrap_or(-1)
}

/// Finds the row of block `id`; -1 when absent.
/// # Safety
/// Valid handle.
#[no_mangle]
pub unsafe extern "C" fn lectern_find(d: *const LecternDoc, id: u32) -> i64 {
    if d.is_null() {
        return -1;
    }
    // SAFETY: non-null handle.
    catch_unwind(AssertUnwindSafe(|| unsafe { (*d).doc.find(id).map(|i| i as i64).unwrap_or(-1) })).unwrap_or(-1)
}

/// # Safety
/// Valid handle; `key`/`value` NUL-terminated; `out` valid or null.
#[no_mangle]
pub unsafe extern "C" fn lectern_set_status(d: *mut LecternDoc, key: *const c_char, value: *const c_char, expect_version: u64, out: *mut LecternStr) -> i32 {
    if key.is_null() || value.is_null() {
        return code(&Error::Protocol("null argument".into()));
    }
    // SAFETY: NUL-terminated strings per contract.
    let k = unsafe { CStr::from_ptr(key) }.to_string_lossy().into_owned();
    let v = unsafe { CStr::from_ptr(value) }.to_string_lossy().into_owned();
    // SAFETY: forwarded contract.
    unsafe { with_json(d, out, move |doc| { let cs = doc.set_status(&k, &v, expect_version)?; Ok(Some(api::changeset_with_meta(0, &cs, doc))) }) }
}

#[no_mangle]
pub extern "C" fn lectern_error_message(code: i32) -> *const c_char {
    let s: &'static [u8] = match code {
        0 => b"ok\0",
        -1 => b"E_INTERNAL: internal error\0",
        -32000 => b"E_IO: input/output error\0",
        -32001 => b"E_NOT_FOUND: no such file\0",
        -32002 => b"E_VERSION: the document changed; refresh and retry\0",
        -32003 => b"E_SYMLINK: refusing to write through a symbolic link\0",
        -32004 => b"E_TOO_LARGE: documents over 4 GiB are not supported\0",
        -32005 => b"E_NOT_UTF8_PATH: path is not UTF-8\0",
        -32006 => b"E_PROTOCOL: bad request\0",
        _ => b"unknown error\0",
    };
    s.as_ptr() as *const c_char
}
