//! The document's bytes: an immutable snapshot of the file.
//!
//! On APFS the file is cloned (`clonefile`, O(1), copy-on-write) into the
//! cache folder, the clone is memory-mapped and unlinked at once. The mapping
//! keeps the clone's inode alive, so a writer truncating or rewriting the
//! original can never pull pages out from under a reader (no SIGBUS), and the
//! pages are clean and file-backed: the kernel can drop them at will and they
//! do not count as the process's dirty memory. Where a clone is impossible
//! (another volume, small file, other OS) the bytes are read into the heap.

use std::fs::{self, File};
use std::io::{self, Read};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Files below this size are read into the heap: a mapping costs a page anyway.
pub const MAP_THRESHOLD: u64 = 64 * 1024;
/// Largest document v1 indexes (block offsets are u32).
pub const MAX_LEN: u64 = u32::MAX as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Fingerprint {
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    pub mtime_ns: i128,
}

impl Fingerprint {
    pub fn of(meta: &fs::Metadata) -> Fingerprint {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Fingerprint {
                dev: meta.dev(),
                ino: meta.ino(),
                size: meta.len(),
                mtime_ns: meta.mtime() as i128 * 1_000_000_000 + meta.mtime_nsec() as i128,
            }
        }
        #[cfg(not(unix))]
        {
            let m = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as i128)
                .unwrap_or(0);
            Fingerprint { dev: 0, ino: 0, size: meta.len(), mtime_ns: m }
        }
    }

    pub fn stat(path: &Path) -> io::Result<Fingerprint> {
        Ok(Fingerprint::of(&fs::metadata(path)?))
    }
}

pub enum Source {
    Mapped(memmap2::Mmap),
    Heap(Vec<u8>),
    Empty,
}

impl Deref for Source {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Source::Mapped(m) => m,
            Source::Heap(v) => v,
            Source::Empty => &[],
        }
    }
}

impl Source {
    pub fn is_mapped(&self) -> bool {
        matches!(self, Source::Mapped(_))
    }
}

/// Where clones are made: must be on the same volume as the documents to be
/// cloned (checked per call), never beside the document itself.
pub fn snapshot_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("LECTERN_SNAPSHOT_DIR") {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    home.join("Library/Caches/Lectern/snap")
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Loads a consistent snapshot of `path`: the fingerprint returned is the
/// file's before and after the copy, so a concurrent write is retried.
pub fn load(path: &Path) -> io::Result<(Source, Fingerprint)> {
    let mut last_err = None;
    for _ in 0..4 {
        let before = Fingerprint::stat(path)?;
        if before.size > MAX_LEN {
            return Err(io::Error::other("E_TOO_LARGE"));
        }
        let src = if before.size >= MAP_THRESHOLD {
            match clone_and_map(path) {
                Ok(m) => Source::Mapped(m),
                Err(_) => read_heap(path)?,
            }
        } else if before.size == 0 {
            Source::Empty
        } else {
            read_heap(path)?
        };
        let after = Fingerprint::stat(path)?;
        if before == after && src.len() as u64 == after.size {
            return Ok((src, after));
        }
        last_err = Some(io::Error::new(io::ErrorKind::Interrupted, "file changed while reading"));
    }
    // A file being rewritten continuously: take what we have; the next
    // refresh corrects it.
    let fp = Fingerprint::stat(path)?;
    let src = read_heap(path)?;
    let _ = last_err;
    let size = src.len() as u64;
    Ok((src, Fingerprint { size, ..fp }))
}

fn read_heap(path: &Path) -> io::Result<Source> {
    let mut f = File::open(path)?;
    let mut v = Vec::new();
    f.read_to_end(&mut v)?;
    v.shrink_to_fit();
    Ok(if v.is_empty() { Source::Empty } else { Source::Heap(v) })
}

#[cfg(target_os = "macos")]
fn clone_and_map(path: &Path) -> io::Result<memmap2::Mmap> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let dir = snapshot_dir();
    fs::create_dir_all(&dir)?;
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let clone = dir.join(format!("{}-{}.snap", std::process::id(), n));
    let src_c = CString::new(path.as_os_str().as_bytes())?;
    let dst_c = CString::new(clone.as_os_str().as_bytes())?;
    // SAFETY: both arguments are valid NUL-terminated paths for the call's duration.
    let rc = unsafe { libc::clonefile(src_c.as_ptr(), dst_c.as_ptr(), 0) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    let file = File::open(&clone);
    let _ = fs::remove_file(&clone); // the mapping keeps the inode alive
    let file = file?;
    // SAFETY: the clone is unlinked and private to this process: no other
    // process can write or truncate it, so the mapping stays valid.
    let map = unsafe { memmap2::Mmap::map(&file)? };
    // A fresh clone has no cached pages: ask for large sequential read-ahead
    // instead of one small fault per page (the scan and the prefix check
    // read the snapshot front to back).
    let _ = map.advise(memmap2::Advice::Sequential);
    let _ = map.advise(memmap2::Advice::WillNeed);
    Ok(map)
}

#[cfg(not(target_os = "macos"))]
fn clone_and_map(_path: &Path) -> io::Result<memmap2::Mmap> {
    let _ = &COUNTER;
    Err(io::Error::new(io::ErrorKind::Unsupported, "no clonefile"))
}
