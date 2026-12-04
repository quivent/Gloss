//! Heading anchors, whole-document tasks, search context (2026-12-04).

use lectern_core::api;
use lectern_core::doc::{slugify, Anchor, Doc, OpenOptions};
use std::fs;

fn open(name: &str, text: &str) -> Doc {
    let base = std::env::var_os("LECTERN_TEST_TMP").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let d = base.join(format!("lectern-nav-{name}-{}", std::process::id()));
    fs::create_dir_all(&d).unwrap();
    let p = d.join("doc.md");
    fs::write(&p, text).unwrap();
    Doc::open_with(&p, OpenOptions { seen_store: false }).unwrap()
}

#[test]
fn slugs_follow_github() {
    assert_eq!(slugify("Phase 2: Build the Index!"), "phase-2-build-the-index");
    assert_eq!(slugify("C# & Rust_core"), "c--rust_core");
    assert_eq!(slugify("Café déjà vu"), "café-déjà-vu");
}

#[test]
fn heading_anchors_resolve_with_duplicates() {
    let d = open("slug", "# Plan\n\n## Notes\n\ntext\n\n## Notes\n\nmore\n\n## Phase 2: Build\n");
    let row = |a: &str| d.resolve(Anchor::parse(a).unwrap()).unwrap();
    assert_eq!(d.heading_text(&d.blocks()[row("h:notes")]), "Notes");
    assert_eq!(row("h:notes"), 1);
    assert_eq!(row("#notes-1"), 3);
    assert_eq!(row("#phase-2-build"), 5);
    assert!(d.resolve(Anchor::parse("h:missing").unwrap()).is_err());
    let o = api::outline(&d, 6);
    assert_eq!(o["headings"][2]["slug"], "notes-1");
}

#[test]
fn tasks_cover_the_whole_document_with_sections() {
    let d = open("tasks", "# A\n\n- [ ] one *em*\n- [x] two\n\n# B\n\npara\n\n1. [ ] three\n   continues\n");
    let t = api::tasks(&d);
    assert_eq!(t["total"], 3);
    assert_eq!(t["done"], 1);
    assert_eq!(t["tasks"][0]["text"], "one em");
    assert_eq!(t["tasks"][0]["heading"], "A");
    assert_eq!(t["tasks"][2]["heading"], "B");
    assert_eq!(t["tasks"][2]["item"], 0);
}

#[test]
fn search_hits_carry_their_line() {
    let d = open("search", "# T\n\nThe budget for the window is tight.\nSecond line.\n");
    let s = api::search(&d, "window", 10, 0);
    assert_eq!(s["hits"][0]["context"], "The budget for the window is tight.");
}

#[test]
fn folded_sections_are_skipped_and_unfold_when_jumped_into() {
    let d = open("fold", "# A\n\na1\n\na2\n\n## A.1\n\na3\n\n# B\n\nb1\n");
    let id = |t: &str| d.blocks().iter().find(|b| String::from_utf8_lossy(d.block_bytes(b)).starts_with(t)).unwrap().id;
    let mut a = api::WindowArgs { fold: vec![id("# A")], ..Default::default() };
    let w = api::window(&d, &a).unwrap();
    let kinds: Vec<&str> = w["blocks"].as_array().unwrap().iter().map(|b| b["id"].as_str().unwrap()).collect();
    assert_eq!(kinds.len(), 3, "heading A, heading B, b1: {w}");
    assert_eq!(w["blocks"][0]["folded"], 4);
    assert_eq!(w["markdown"], "# A\n\n# B\n\nb1");
    assert_eq!(w["folds"].as_array().unwrap().len(), 1);
    // Anchoring inside the folded section drops that fold.
    a.anchor = Anchor::parse(&lectern_core::doc::id_str(id("a3"))).unwrap();
    a.before = 0;
    let w = api::window(&d, &a).unwrap();
    assert_eq!(w["folds"].as_array().unwrap().len(), 0);
    assert!(w["markdown"].as_str().unwrap().starts_with("a3"));
}
