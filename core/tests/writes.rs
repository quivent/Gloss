//! Writes are byte-exact and refuse anything uncertain (audit 2026-12-04).

use gloss_core::doc::{Doc, OpenOptions};
use gloss_core::scan::Kind;
use std::fs;
use std::path::PathBuf;

fn dir(name: &str) -> PathBuf {
    let base = std::env::var_os("GLOSS_TEST_TMP").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let d = base.join(format!("gloss-writes-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn opts() -> OpenOptions {
    OpenOptions { seen_store: false }
}

fn list_id(d: &Doc) -> u32 {
    d.blocks().iter().find(|b| b.kind() == Kind::List).unwrap().id
}

#[test]
fn toggle_in_invalid_utf8_flips_the_right_byte_only() {
    let d = dir("utf8");
    let p = d.join("a.md");
    let mut bytes = b"# Title \xff\xfe broken\n\n- [ ] one \xc3\n- [ ] two\n".to_vec();
    fs::write(&p, &bytes).unwrap();
    let mut doc = Doc::open_with(&p, opts()).unwrap();
    let id = list_id(&doc);
    doc.toggle_task(id, 1, true, doc.version()).unwrap();
    let after = fs::read(&p).unwrap();
    let i = bytes.windows(9).position(|w| w == b"- [ ] two").unwrap() + 3;
    bytes[i] = b'x';
    assert_eq!(after, bytes, "only the second task's mark may change");
}

#[test]
fn set_status_keeps_bytes_and_crlf() {
    let d = dir("crlf");
    let p = d.join("a.md");
    let src = b"---\r\ntitle: T\r\nstatus: draft\r\n---\r\n\r\n# H \xff\r\n".to_vec();
    fs::write(&p, &src).unwrap();
    let mut doc = Doc::open_with(&p, opts()).unwrap();
    assert_eq!(doc.blocks()[0].kind(), Kind::FrontMatter);
    doc.set_status("status", "done", doc.version()).unwrap();
    let after = fs::read(&p).unwrap();
    assert_eq!(after, b"---\r\ntitle: T\r\nstatus: done\r\n---\r\n\r\n# H \xff\r\n".to_vec());
    doc.set_status("owner", "jay", doc.version()).unwrap();
    let after = fs::read(&p).unwrap();
    assert!(after.starts_with(b"---\r\ntitle: T\r\nstatus: done\r\nowner: jay\r\n---\r\n"), "{}", String::from_utf8_lossy(&after));
}

#[test]
fn set_status_creates_front_matter() {
    let d = dir("fm");
    let p = d.join("a.md");
    fs::write(&p, "# H\n").unwrap();
    let mut doc = Doc::open_with(&p, opts()).unwrap();
    doc.set_status("status", "draft", doc.version()).unwrap();
    assert_eq!(fs::read_to_string(&p).unwrap(), "---\nstatus: draft\n---\n\n# H\n");
    assert_eq!(doc.front_matter(), vec![("status".to_string(), "draft".to_string())]);
}

#[test]
fn stale_version_and_outside_writes_are_refused() {
    let d = dir("stale");
    let p = d.join("a.md");
    fs::write(&p, "- [ ] one\n").unwrap();
    let mut doc = Doc::open_with(&p, opts()).unwrap();
    let id = list_id(&doc);
    // An agent writes after we read but before we refresh.
    fs::write(&p, "- [ ] one\n- [ ] added by an agent\n").unwrap();
    assert!(matches!(doc.toggle_task(id, 0, true, doc.version()), Err(gloss_core::Error::Version)));
    assert_eq!(fs::read_to_string(&p).unwrap(), "- [ ] one\n- [ ] added by an agent\n", "the agent's write survives");
}

#[test]
fn symlinks_are_not_written_through() {
    let d = dir("link");
    let real = d.join("real.md");
    let link = d.join("link.md");
    fs::write(&real, "- [ ] one\n").unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let mut doc = Doc::open_with(&link, opts()).unwrap();
    let id = list_id(&doc);
    assert!(matches!(doc.toggle_task(id, 0, true, doc.version()), Err(gloss_core::Error::Symlink)));
    assert_eq!(fs::read_to_string(&real).unwrap(), "- [ ] one\n");
}

#[test]
fn file_mode_is_kept() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir("mode");
    let p = d.join("a.md");
    fs::write(&p, "- [ ] one\n").unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o640)).unwrap();
    let mut doc = Doc::open_with(&p, opts()).unwrap();
    let id = list_id(&doc);
    doc.toggle_task(id, 0, true, doc.version()).unwrap();
    assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o640);
    assert!(fs::read_dir(&d).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().contains(".tmp")), "no temp file left");
}

// ---- edit (decision 0013) -------------------------------------------------------

use gloss_core::doc::EditAt;

fn id_of(d: &Doc, text: &str) -> u32 {
    d.blocks().iter().find(|b| String::from_utf8_lossy(d.block_bytes(b)).contains(text)).unwrap().id
}

#[test]
fn edit_replaces_inserts_and_deletes_blocks_byte_exactly() {
    let d = dir("edit");
    let p = d.join("a.md");
    fs::write(&p, b"# Title\n\nFirst para.\n\n- [ ] task\n\nLast para.\n").unwrap();
    let mut doc = Doc::open_with(&p, opts()).unwrap();
    // Replace one block; the others keep their bytes.
    doc.edit(EditAt::Block(id_of(&doc, "First")), "First para, edited\nover two lines.", doc.version()).unwrap();
    assert_eq!(fs::read_to_string(&p).unwrap(), "# Title\n\nFirst para, edited\nover two lines.\n\n- [ ] task\n\nLast para.\n");
    // Insert after a block, and at the top.
    doc.edit(EditAt::After(id_of(&doc, "task")), "\n\nInserted.\n\n", doc.version()).unwrap();
    doc.edit(EditAt::Top, "Above the title.", doc.version()).unwrap();
    assert_eq!(fs::read_to_string(&p).unwrap(), "Above the title.\n\n# Title\n\nFirst para, edited\nover two lines.\n\n- [ ] task\n\nInserted.\n\nLast para.\n");
    // Delete a middle block and the last block: no stray blank lines left.
    doc.edit(EditAt::Block(id_of(&doc, "Inserted")), "", doc.version()).unwrap();
    doc.edit(EditAt::Block(id_of(&doc, "Last")), "  \n", doc.version()).unwrap();
    assert_eq!(fs::read_to_string(&p).unwrap(), "Above the title.\n\n# Title\n\nFirst para, edited\nover two lines.\n\n- [ ] task\n");
    // The document stays consistent with a fresh open.
    let fresh = Doc::open_with(&p, opts()).unwrap();
    assert_eq!(doc.blocks().len(), fresh.blocks().len());
}

#[test]
fn edit_keeps_crlf_front_matter_and_invalid_utf8() {
    let d = dir("edit-crlf");
    let p = d.join("a.md");
    let src = b"---\r\ntitle: T\r\n---\r\n\r\n# H \xff\r\n\r\nBody\r\n".to_vec();
    fs::write(&p, &src).unwrap();
    let mut doc = Doc::open_with(&p, opts()).unwrap();
    doc.edit(EditAt::Block(id_of(&doc, "Body")), "New body\nline two", doc.version()).unwrap();
    doc.edit(EditAt::Top, "Intro", doc.version()).unwrap();
    assert_eq!(fs::read(&p).unwrap(), b"---\r\ntitle: T\r\n---\r\n\r\nIntro\r\n\r\n# H \xff\r\n\r\nNew body\r\nline two\r\n".to_vec());
}

#[test]
fn edit_refuses_a_stale_version_and_an_agents_write_survives() {
    let d = dir("edit-stale");
    let p = d.join("a.md");
    fs::write(&p, b"# T\n\nPara.\n").unwrap();
    let mut doc = Doc::open_with(&p, opts()).unwrap();
    let id = id_of(&doc, "Para");
    let v = doc.version();
    // An agent writes between our read and our save.
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(&p, b"# T\n\nPara.\n\nAgent line.\n").unwrap();
    assert!(doc.edit(EditAt::Block(id), "Mine.", v).is_err(), "a stale edit must be refused");
    assert_eq!(fs::read_to_string(&p).unwrap(), "# T\n\nPara.\n\nAgent line.\n");
    // Unknown blocks and empty inserts are refused too.
    doc.refresh().unwrap();
    assert!(doc.edit(EditAt::Block(0xdead_beef), "x", doc.version()).is_err());
    assert!(doc.edit(EditAt::After(id), "\n\n", doc.version()).is_err());
}

#[cfg(unix)]
#[test]
fn edit_refuses_a_symlink() {
    let d = dir("edit-link");
    let real = d.join("real.md");
    let link = d.join("link.md");
    fs::write(&real, b"# T\n\nPara.\n").unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let mut doc = Doc::open_with(&link, opts()).unwrap();
    let id = id_of(&doc, "Para");
    assert!(doc.edit(EditAt::Block(id), "x", doc.version()).is_err());
    assert_eq!(fs::read_to_string(&real).unwrap(), "# T\n\nPara.\n");
}
