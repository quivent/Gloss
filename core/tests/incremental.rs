//! Fixed-seed random edits (METHODS §3): after every edit, the incrementally
//! updated index must equal a full rescan of the new file, ids must be
//! unique, and applying the ChangeSet to the old id sequence must give the
//! new one (what every frontend does).

use lectern_core::corpus::Rng;
use lectern_core::doc::{scan_blocks, Doc, OpenOptions};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

const SNIPPETS: &[&str] = &[
    "\n", "\n\n", "# ", "## Heading\n", "- ", "- [ ] task\n", "- [x] ", "```\n", "~~~\n", "> ", "| a | b |\n",
    "|---|---|\n", "    ", "text ", "===\n", "---\n", "1. ", "2) ", "<div>\n", "</div>\n", "[a]: /u\n",
    "[^n]: note\n", "\t", "*", "`", "<!-- ", " -->\n", "word\n", "  - nested\n", "[x]", "\"title\"\n", "\r\n",
];

fn tmpdir(name: &str) -> PathBuf {
    let base = std::env::var_os("LECTERN_TEST_TMP").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let d = base.join(format!("lectern-inc-{}-{}", name, std::process::id()));
    fs::create_dir_all(&d).unwrap();
    d
}

fn floor_char(s: &str, mut i: usize) -> usize {
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn edit(r: &mut Rng, text: &mut String) {
    let len = text.len();
    match r.below(10) {
        0..=3 => {
            let at = floor_char(text, r.below(len as u64 + 1) as usize);
            let n = 1 + r.below(3);
            let mut ins = String::new();
            for _ in 0..n {
                ins.push_str(r.pick(SNIPPETS));
            }
            text.insert_str(at, &ins);
        }
        4..=5 if len > 0 => {
            let a = floor_char(text, r.below(len as u64) as usize);
            let b = floor_char(text, (a + 1 + r.below(200) as usize).min(len));
            text.replace_range(a..b.max(a), "");
        }
        6 if len > 0 => {
            let a = floor_char(text, r.below(len as u64) as usize);
            let b = floor_char(text, (a + 1 + r.below(40) as usize).min(len));
            let rep = *r.pick(SNIPPETS);
            text.replace_range(a..b.max(a), rep);
        }
        7 => {
            let mut h = 0;
            text.push_str(&lectern_core::corpus::block(r, &mut h));
            text.push_str("\n\n");
        }
        8 if len > 10 => {
            let at = floor_char(text, len - r.below((len / 10) as u64 + 1) as usize);
            text.truncate(at);
        }
        _ => {
            // toggle a task box somewhere
            if let Some(i) = text.find("[ ]") {
                text.replace_range(i..i + 3, "[x]");
            } else {
                text.push_str("\n- [ ] new task\n");
            }
        }
    }
}

fn apply(old: &[u32], cs: &lectern_core::ChangeSet) -> Vec<u32> {
    let removed: HashSet<u32> = cs.removed.iter().copied().collect();
    let mut v: Vec<u32> = old.iter().copied().filter(|i| !removed.contains(i)).collect();
    for &(id, after) in &cs.inserted {
        let pos = match after {
            None => 0,
            Some(a) => v.iter().position(|&x| x == a).map(|p| p + 1).expect("insert after unknown id"),
        };
        v.insert(pos, id);
    }
    v
}

fn run(seed: u64, start_len: usize, steps: usize) {
    // Tiny chunks, so random edits constantly split, merge and re-split oversized blocks.
    lectern_core::scan::CHUNK.store(200, std::sync::atomic::Ordering::Relaxed);
    let dir = tmpdir(&format!("s{seed}"));
    let path = dir.join("doc.md");
    let mut text = lectern_core::corpus::document(seed, start_len);
    fs::write(&path, &text).unwrap();
    let mut doc = Doc::open_with(&path, OpenOptions { seen_store: false }).unwrap();
    let mut r = Rng::new(seed ^ 0xABCDEF);
    for step in 0..steps {
        let before_ids: Vec<u32> = doc.blocks().iter().map(|b| b.id).collect();
        let before_text = text.clone();
        edit(&mut r, &mut text);
        fs::write(&path, &text).unwrap();
        // make sure the fingerprint moves even within one mtime tick
        let cs = doc.refresh().unwrap();
        let full = scan_blocks(text.as_bytes());
        let got = doc.blocks();
        let strip = |b: &lectern_core::Block| (b.offset, b.len, b.hash, b.kind, b.level, b.flags & !64, b.tasks);
        let a: Vec<_> = got.iter().map(strip).collect();
        let e: Vec<_> = full.iter().map(strip).collect();
        if a != e {
            let first = a.iter().zip(&e).position(|(x, y)| x != y).unwrap_or(a.len().min(e.len()));
            if std::env::var_os("LECTERN_DEBUG").is_some() {
                eprintln!("BEFORE: {:?}\nAFTER:  {:?}", before_text, text);
            }
            panic!(
                "seed {seed} step {step}: index differs from rescan at block {first} (got {} blocks, want {})\nincremental: {:?}\nrescan:      {:?}",
                a.len(), e.len(), a.get(first), e.get(first)
            );
        }
        let ids: HashSet<u32> = got.iter().map(|b| b.id).collect();
        assert_eq!(ids.len(), got.len(), "seed {seed} step {step}: duplicate ids");
        let now_ids: Vec<u32> = got.iter().map(|b| b.id).collect();
        match cs {
            Some(cs) => assert_eq!(apply(&before_ids, &cs), now_ids, "seed {seed} step {step}: changeset does not replay"),
            None => assert_eq!(before_ids, now_ids, "seed {seed} step {step}: ids moved without a changeset"),
        }
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn random_edits_match_rescan() {
    let seeds: u64 = std::env::var("LECTERN_SEEDS").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
    let steps: usize = std::env::var("LECTERN_STEPS").ok().and_then(|v| v.parse().ok()).unwrap_or(250);
    let first: u64 = std::env::var("LECTERN_SEED_FROM").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    for seed in first..seeds {
        run(seed, 3_000 + (seed as usize % 7) * 2_000, steps);
    }
}

#[test]
fn append_only_growth() {
    // An agent writing a report line by line.
    let dir = tmpdir("append");
    let path = dir.join("r.md");
    fs::write(&path, "# Report\n\n").unwrap();
    let mut doc = Doc::open_with(&path, OpenOptions { seen_store: false }).unwrap();
    let mut text = String::from("# Report\n\n");
    let mut r = Rng::new(7);
    let mut h = 0;
    for _ in 0..400 {
        let b = lectern_core::corpus::block(&mut r, &mut h);
        for line in b.split_inclusive('\n') {
            text.push_str(line);
            fs::write(&path, &text).unwrap();
            doc.refresh().unwrap();
        }
        text.push_str("\n\n");
        fs::write(&path, &text).unwrap();
        doc.refresh().unwrap();
    }
    let full = scan_blocks(text.as_bytes());
    assert_eq!(doc.blocks().len(), full.len());
    let _ = fs::remove_dir_all(&dir);
}
