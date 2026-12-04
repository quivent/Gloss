//! The seen store across processes (audit 2026-12-04): marks merge instead of
//! overwriting, propagate between open documents, and removals leave a count.
//! Two `Doc`s on one file stand in for Lectern.app and the daemon.

use lectern_core::doc::Doc;
use std::fs;
use std::path::PathBuf;

fn setup(name: &str) -> PathBuf {
    let base = std::env::var_os("LECTERN_TEST_TMP").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let d = base.join(format!("lectern-seen-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    // One store for this test binary; tests use distinct document paths.
    std::env::set_var("LECTERN_SEEN_DIR", base.join(format!("lectern-seen-store-{}", std::process::id())));
    d
}

fn para(d: &Doc, text: &str) -> u32 {
    d.blocks().iter().find(|b| String::from_utf8_lossy(d.block_bytes(b)).contains(text)).unwrap().id
}

#[test]
fn marks_from_two_processes_merge_and_sync() {
    let d = setup("merge");
    let p = d.join("doc.md");
    fs::write(&p, "# T\n\nalpha\n").unwrap();
    let mut app = Doc::open(&p).unwrap(); // first open: baseline, all seen
    let mut pane = Doc::open(&p).unwrap();
    fs::write(&p, "# T\n\nalpha\n\nbeta\n\ngamma\n").unwrap();
    app.refresh().unwrap();
    pane.refresh().unwrap();
    assert_eq!(app.unseen(), 2);
    assert_eq!(pane.unseen(), 2);
    // The app sees beta, the pane sees gamma: neither may erase the other.
    let b = para(&app, "beta");
    app.mark_seen(Some(&[b]));
    let g = para(&pane, "gamma");
    pane.mark_seen(Some(&[g]));
    // Each picks up the other's mark live.
    std::thread::sleep(std::time::Duration::from_millis(20));
    app.sync_seen();
    pane.sync_seen();
    assert_eq!(app.unseen(), 0, "app sees the pane's mark");
    assert_eq!(pane.unseen(), 0, "pane sees the app's mark");
    // A third open (next session) starts with both marks.
    let later = Doc::open(&p).unwrap();
    assert_eq!(later.unseen(), 0);
}

#[test]
fn removals_leave_a_count_until_seen() {
    let d = setup("removed");
    let p = d.join("doc.md");
    fs::write(&p, "# T\n\none\n\ntwo\n\nthree\n").unwrap();
    let mut doc = Doc::open(&p).unwrap();
    fs::write(&p, "# T\n\none\n").unwrap();
    let cs = doc.refresh().unwrap().unwrap();
    assert_eq!(cs.removed.len(), 2);
    assert_eq!(cs.removed_unseen, 2);
    assert_eq!(doc.removed_unseen(), 2);
    doc.mark_seen(None);
    assert_eq!(doc.removed_unseen(), 0);
}
