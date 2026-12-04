//! Parity with pulldown-cmark (METHODS §3): every block boundary Lectern
//! emits must be a top-level boundary for pulldown-cmark (soundness), and
//! every top-level heading pulldown-cmark finds must be in Lectern's outline.
//! Coverage (how many pulldown boundaries Lectern also finds) is reported.

use lectern_core::doc::scan_blocks;
use lectern_core::render::options;
use lectern_core::scan::{Kind, F_HAS_REFS};
use pulldown_cmark::{Event, Parser, Tag};
use std::collections::HashSet;

fn line_start(s: &[u8], off: usize) -> usize {
    s[..off.min(s.len())].iter().rposition(|&b| b == b'\n').map(|i| i + 1).unwrap_or(0)
}

struct Report {
    boundaries: usize,
    found: usize,
    unsound: Vec<(String, usize)>,
    missing_headings: Vec<(String, usize)>,
}

fn check(name: &str, md: &str, rep: &mut Report) {
    let s = md.as_bytes();
    let mut starts = HashSet::new();
    let mut heads = HashSet::new();
    let mut depth = 0usize;
    for (ev, r) in Parser::new_ext(md, options()).into_offset_iter() {
        match ev {
            Event::Start(t) => {
                if depth == 0 {
                    starts.insert(line_start(s, r.start));
                    if matches!(t, Tag::Heading { .. }) {
                        heads.insert(line_start(s, r.start));
                    }
                }
                depth += 1;
            }
            Event::End(_) => depth -= 1,
            _ => {
                if depth == 0 {
                    starts.insert(line_start(s, r.start));
                }
            }
        }
    }
    let blocks = scan_blocks(s);
    let mine: HashSet<usize> = blocks.iter().map(|b| b.offset as usize).collect();
    for b in &blocks {
        let k = b.kind();
        if k == Kind::RefDef || k == Kind::FrontMatter || b.flags & F_HAS_REFS != 0 || b.flags & lectern_core::scan::F_CONT != 0 {
            continue; // definitions produce no events
        }
        if !starts.contains(&(b.offset as usize)) {
            rep.unsound.push((name.to_string(), b.offset as usize));
        }
    }
    let my_heads: HashSet<usize> =
        blocks.iter().filter(|b| b.kind() == Kind::Heading).map(|b| b.offset as usize).collect();
    let fm_end = blocks.first().filter(|b| b.kind() == Kind::FrontMatter).map(|b| b.end()).unwrap_or(0);
    for h in &heads {
        if *h < fm_end {
            continue; // pulldown reads front matter as an hr and a setext heading
        }
        if !my_heads.contains(h) {
            rep.missing_headings.push((name.to_string(), *h));
        }
    }
    rep.boundaries += starts.len();
    rep.found += starts.iter().filter(|x| mine.contains(x)).count();
}

fn run(examples: &[(String, String)]) -> Report {
    let mut rep = Report { boundaries: 0, found: 0, unsound: Vec::new(), missing_headings: Vec::new() };
    for (n, md) in examples {
        check(n, md, &mut rep);
    }
    rep
}

fn load_examples() -> Vec<(String, String)> {
    let raw = include_str!("fixtures/examples.json");
    let v: serde_json::Value = serde_json::from_str(raw).unwrap();
    v.as_array()
        .unwrap()
        .iter()
        .map(|e| (e["name"].as_str().unwrap().to_string(), e["md"].as_str().unwrap().to_string()))
        .collect()
}

#[test]
fn corpus_is_sound_and_complete() {
    let docs: Vec<(String, String)> =
        (0..20).map(|seed| (format!("corpus-{seed}"), lectern_core::corpus::document(seed, 40_000))).collect();
    let rep = run(&docs);
    assert!(rep.unsound.is_empty(), "unsound boundaries in generated corpus: {:?}", &rep.unsound[..rep.unsound.len().min(10)]);
    assert!(rep.missing_headings.is_empty(), "missing headings: {:?}", &rep.missing_headings[..rep.missing_headings.len().min(10)]);
    let cov = rep.found as f64 / rep.boundaries as f64;
    eprintln!("corpus coverage {:.2}% of {} boundaries", cov * 100.0, rep.boundaries);
    assert!(cov > 0.97, "coverage {cov}");
}

#[test]
fn spec_examples_report() {
    let ex = load_examples();
    let rep = run(&ex);
    let cov = rep.found as f64 / rep.boundaries as f64;
    eprintln!(
        "spec+gfm examples: {} examples, {} pulldown boundaries, coverage {:.2}%, unsound {}, missing headings {}",
        ex.len(), rep.boundaries, cov * 100.0, rep.unsound.len(), rep.missing_headings.len()
    );
    for (n, off) in rep.unsound.iter().take(40) {
        eprintln!("  unsound: {n} @ {off}");
    }
    for (n, off) in rep.missing_headings.iter().take(40) {
        eprintln!("  missing heading: {n} @ {off}");
    }
    // Ratchet (docs/decisions/0002): soundness is absolute; the two known
    // missing headings are pathological regression inputs.
    assert!(rep.unsound.is_empty(), "unsound boundaries");
    assert!(rep.missing_headings.len() <= 2, "missing headings grew");
    assert!(cov > 0.97, "coverage {cov}");
}
