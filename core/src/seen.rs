//! The seen store (SPECIFICATION §4.11): per document, the sorted content
//! hashes of blocks the reader has seen. Shared by every frontend; never
//! written beside the document; holds no text.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use xxhash_rust::xxh3::xxh3_64;

const MAGIC: &[u8] = b"LSEEN1\n";
pub const MAX_FILES: usize = 2000;
pub const MAX_BYTES: u64 = 64 << 20;

pub fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("LECTERN_SEEN_DIR") {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    home.join("Library/Application Support/Lectern/seen")
}

pub fn file_for(real: &Path) -> PathBuf {
    let h = xxh3_64(real.as_os_str().as_encoded_bytes());
    dir().join(format!("{h:016x}.seen"))
}

pub fn load(real: &Path) -> Option<Vec<u64>> {
    let b = fs::read(file_for(real)).ok()?;
    if !b.starts_with(MAGIC) {
        return None;
    }
    let rest = &b[MAGIC.len()..];
    let nl = memchr::memchr(b'\n', rest)?;
    if &rest[..nl] != real.as_os_str().as_encoded_bytes() {
        return None; // hash collision with another path
    }
    let body = &rest[nl + 1..];
    if body.len() < 8 {
        return None;
    }
    let n = u64::from_le_bytes(body[..8].try_into().ok()?) as usize;
    let data = &body[8..];
    if data.len() < n * 8 {
        return None;
    }
    let mut v: Vec<u64> = (0..n).map(|i| u64::from_le_bytes(data[i * 8..i * 8 + 8].try_into().unwrap())).collect();
    v.sort_unstable();
    Some(v)
}

/// Records `seen` (sorted hashes this process has seen) for `real`, merged
/// with what other processes recorded: a block is only ever marked seen,
/// never unseen, so the union is right and nothing is lost. Hashes no
/// longer in the document (`current`, sorted) are dropped once the union
/// grows past twice its size. Read-modify-write runs under a file lock.
/// Returns the merged set, so the writer can adopt the others' marks too.
pub fn save(real: &Path, seen: &[u64], current: &[u64]) -> io::Result<Vec<u64>> {
    let d = dir();
    fs::create_dir_all(&d)?;
    let target = file_for(real);
    let lock = fs::OpenOptions::new().create(true).write(true).truncate(false).open(d.join(".lock"))?;
    lock.lock()?;
    let existed = target.exists();
    let mut merged: Vec<u64> = match load(real) {
        Some(prev) => {
            let mut v = Vec::with_capacity(prev.len() + seen.len());
            v.extend_from_slice(&prev);
            v.extend_from_slice(seen);
            v.sort_unstable();
            v.dedup();
            if v.len() > (2 * current.len()).max(1024) {
                v.retain(|h| current.binary_search(h).is_ok() || seen.binary_search(h).is_ok());
            }
            v
        }
        None => seen.to_vec(),
    };
    merged.shrink_to_fit();
    let tmp = target.with_extension(format!("tmp{}", std::process::id()));
    {
        let mut f = io::BufWriter::new(fs::File::create(&tmp)?);
        f.write_all(MAGIC)?;
        f.write_all(real.as_os_str().as_encoded_bytes())?;
        f.write_all(b"\n")?;
        f.write_all(&(merged.len() as u64).to_le_bytes())?;
        for h in &merged {
            f.write_all(&h.to_le_bytes())?;
        }
        f.flush()?;
    }
    fs::rename(&tmp, &target)?;
    drop(lock);
    if !existed {
        let _ = prune(&d);
    }
    Ok(merged)
}

/// Identity of the store entry for `real` as last written: inode and mtime.
/// Every save renames a new file into place, so the inode changes even when
/// two saves land within one mtime tick.
pub fn modified(real: &Path) -> Option<(u64, std::time::SystemTime)> {
    use std::os::unix::fs::MetadataExt;
    let m = fs::metadata(file_for(real)).ok()?;
    Some((m.ino(), m.modified().ok()?))
}

/// Keeps the store within MAX_FILES and MAX_BYTES, oldest first out.
pub fn prune(d: &Path) -> io::Result<usize> {
    let mut entries: Vec<(std::time::SystemTime, u64, PathBuf)> = fs::read_dir(d)?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map(|x| x == "seen").unwrap_or(false))
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    let total: u64 = entries.iter().map(|e| e.1).sum();
    if entries.len() <= MAX_FILES && total <= MAX_BYTES {
        return Ok(0);
    }
    entries.sort_by_key(|e| e.0);
    let mut count = entries.len();
    let mut bytes = total;
    let mut removed = 0;
    for (_, len, p) in entries {
        if count <= MAX_FILES && bytes <= MAX_BYTES {
            break;
        }
        if fs::remove_file(&p).is_ok() {
            removed += 1;
            count -= 1;
            bytes -= len;
        }
    }
    Ok(removed)
}

/// Removes the entry for one document, or every entry.
pub fn clear(real: Option<&Path>) -> io::Result<usize> {
    match real {
        Some(p) => Ok(fs::remove_file(file_for(p)).map(|_| 1).unwrap_or(0)),
        None => {
            let mut n = 0;
            if let Ok(rd) = fs::read_dir(dir()) {
                for e in rd.flatten() {
                    if fs::remove_file(e.path()).is_ok() {
                        n += 1;
                    }
                }
            }
            Ok(n)
        }
    }
}
