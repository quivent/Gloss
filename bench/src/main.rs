//! lectern-bench: measures the budgets of SPECIFICATION §7.
//!
//!   lectern-bench gen [--sizes 0.1,1,10,50]      write the corpus to bench/corpus
//!   lectern-bench core [--quick|--full]          in-process budgets (B1 B2 B5 B7 B8 B9 B12)
//!   lectern-bench app <App.app> <file.md>...     black-box: window, settle, footprint
//!   lectern-bench capacity <App.app> [--max MB]  black-box capacity ladder (B14)
//!
//! Reports are printed as JSON and written to docs/bench/ as Markdown.

mod apps;

use lectern_core::api::{self, WindowArgs};
use lectern_core::doc::{Anchor, Doc, OpenOptions};
use serde_json::{json, Value};
use std::alloc::{GlobalAlloc, Layout, System};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Instant;

/// Counts live heap bytes, so B2 is measured, not estimated.
struct Counting;
static LIVE: AtomicIsize = AtomicIsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        // SAFETY: forwarding the caller's layout to the system allocator.
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as isize, Ordering::Relaxed);
        // SAFETY: p was allocated by System.alloc with layout l.
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        LIVE.fetch_add(n as isize - l.size() as isize, Ordering::Relaxed);
        // SAFETY: forwarding a valid realloc.
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static A: Counting = Counting;

fn live() -> isize {
    LIVE.load(Ordering::Relaxed)
}

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

pub fn corpus_dir() -> PathBuf {
    std::env::var_os("LECTERN_CORPUS").map(PathBuf::from).unwrap_or_else(|| root().join("bench/corpus"))
}

pub fn corpus_file(mb: f64) -> PathBuf {
    let p = corpus_dir().join(format!("corpus-{}.md", label(mb)));
    if !p.exists() {
        fs::create_dir_all(corpus_dir()).unwrap();
        fs::write(&p, lectern_core::corpus::document(42, (mb * 1e6) as usize)).unwrap();
    }
    p
}

pub fn label(mb: f64) -> String {
    if mb < 1.0 {
        format!("{}k", (mb * 1000.0).round() as u64)
    } else {
        format!("{}m", mb.round() as u64)
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn round(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn opts() -> OpenOptions {
    OpenOptions { seen_store: false }
}

fn core_size(mb: f64, scratch: &Path) -> Value {
    let src = corpus_file(mb);
    // Open (B7) and heap (B2).
    let mut opens = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        let d = Doc::open_with(&src, opts()).unwrap();
        opens.push(ms(t));
        drop(d);
    }
    let before = live();
    let doc = Doc::open_with(&src, opts()).unwrap();
    let heap_doc = live() - before;
    let blocks = doc.blocks().len();
    // Window (pane/app draw path).
    let mid = format!("i:{}", blocks / 2);
    let mut wins = Vec::new();
    let mut wins_ops = Vec::new();
    for _ in 0..9 {
        let a = WindowArgs { anchor: Anchor::parse(&mid).unwrap(), ..Default::default() };
        let t = Instant::now();
        let w = api::window(&doc, &a).unwrap();
        wins.push(ms(t));
        std::hint::black_box(w);
        let a = WindowArgs { anchor: Anchor::parse(&mid).unwrap(), ops: true, ..Default::default() };
        let t = Instant::now();
        let w = api::window(&doc, &a).unwrap();
        wins_ops.push(ms(t));
        std::hint::black_box(w);
    }
    let peak_window_heap = {
        let b = live();
        let a = WindowArgs { anchor: Anchor::parse(&mid).unwrap(), ops: true, ..Default::default() };
        let w = api::window(&doc, &a).unwrap();
        let used = live() - b;
        drop(w);
        used
    };
    // Search near the end.
    let t = Instant::now();
    let (hits, _) = doc.search("Section", 1_000_000, doc.source().len() * 9 / 10);
    let search_ms = ms(t);
    drop(doc);

    // Refresh after appends (B8) and a mid-file edit (B9), on a private copy.
    let copy = scratch.join(format!("copy-{}.md", label(mb)));
    fs::copy(&src, &copy).unwrap();
    let mut d = Doc::open_with(&copy, opts()).unwrap();
    let mut appends = Vec::new();
    let mut r = lectern_core::corpus::Rng::new(9);
    let mut h = 0;
    let mut text = fs::read_to_string(&copy).unwrap();
    for _ in 0..15 {
        let mut add = String::new();
        while add.len() < 4000 {
            add.push_str(&lectern_core::corpus::block(&mut r, &mut h));
            add.push_str("\n\n");
        }
        text.push_str(&add);
        fs::write(&copy, &text).unwrap();
        let t = Instant::now();
        let cs = d.refresh().unwrap();
        appends.push(ms(t));
        assert!(cs.is_some());
    }
    let mut mids = Vec::new();
    for k in 0..9 {
        let at = text.len() / 2 + k * 977;
        let at = (at..text.len()).find(|&i| text.is_char_boundary(i)).unwrap();
        text.insert_str(at, "edited ");
        fs::write(&copy, &text).unwrap();
        let t = Instant::now();
        d.refresh().unwrap();
        mids.push(ms(t));
    }
    drop(d);
    let _ = fs::remove_file(&copy);

    json!({
        "size": label(mb),
        "bytes": fs::metadata(&src).unwrap().len(),
        "blocks": blocks,
        "bytes_per_block_record": std::mem::size_of::<lectern_core::Block>(),
        "open_ms_median": round(median(opens)),
        "heap_bytes_doc": heap_doc,
        "heap_mb_per_doc_mb": round(heap_doc as f64 / (mb * 1e6)),
        "window_ms_median": round(median(wins)),
        "window_ops_ms_median": round(median(wins_ops)),
        "window_ops_transient_heap_bytes": peak_window_heap,
        "search_ms_last_10pct": round(search_ms),
        "search_hits": hits.len(),
        "append_4kb_refresh_ms_median": round(median(appends)),
        "mid_edit_refresh_ms_median": round(median(mids)),
    })
}

/// B12: the progress result of a spec with 40 tasks in 6 sections, bare
/// (tasks only) and realistic (each section with prose, like a real spec).
fn progress_tokens(scratch: &Path) -> Value {
    json!({ "bare": progress_case(scratch, 0), "with_prose": progress_case(scratch, 3500) })
}

fn progress_case(scratch: &Path, prose_per_section: usize) -> Value {
    let mut r = lectern_core::corpus::Rng::new(3);
    let mut s = String::from("# Spec\n\n");
    for sec in 0..6 {
        s.push_str(&format!("## Phase {sec}: build the {} part\n\nSome prose about this phase.\n\n", ["index", "window", "pane", "app", "api", "bench"][sec]));
        let mut prose = String::new();
        while prose.len() < prose_per_section {
            let mut h = 0;
            let b = lectern_core::corpus::block(&mut r, &mut h);
            if !b.starts_with('#') && !b.contains("- [") {
                prose.push_str(&b);
                prose.push_str("\n\n");
            }
        }
        s.push_str(&prose);
        let n = if sec < 4 { 7 } else { 6 };
        for t in 0..n {
            s.push_str(&format!("- [{}] Task {t} of phase {sec}: implement and test the thing\n", if t % 3 == 0 { "x" } else { " " }));
        }
        s.push('\n');
    }
    let p = scratch.join(format!("spec40-{prose_per_section}.md"));
    fs::write(&p, &s).unwrap();
    let d = Doc::open_with(&p, opts()).unwrap();
    let out = api::progress(&d).to_string();
    let full_tokens = s.len() / 4;
    json!({
        "doc_bytes": s.len(),
        "tasks": d.progress_total().1,
        "progress_json_chars": out.len(),
        "progress_tokens_est": out.len() / 4,
        "full_read_tokens_est": full_tokens,
        "ratio": round(out.len() as f64 / s.len() as f64),
        "note": "tokens estimated as characters / 4",
    })
}

/// B5: daemon RSS/footprint with 20 open documents of 1 MB.
fn daemon_twenty(scratch: &Path) -> Value {
    let bin = root().join("target/release/lectern");
    if !bin.exists() {
        return json!({ "skipped": "build target/release/lectern first" });
    }
    let sock = scratch.join("sock");
    let _ = fs::create_dir_all(&sock);
    let src = corpus_file(1.0);
    let mut paths = Vec::new();
    for i in 0..20 {
        let p = scratch.join(format!("d{i}.md"));
        let mut t = fs::read_to_string(&src).unwrap();
        t.push_str(&format!("\n\nUnique tail {i}\n"));
        fs::write(&p, t).unwrap();
        paths.push(p);
    }
    let mut daemon = std::process::Command::new(&bin)
        .arg("daemon")
        .env("LECTERN_SOCKET_DIR", &sock)
        .env("LECTERN_SEEN_DIR", scratch.join("seen"))
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    for p in &paths {
        let out = std::process::Command::new(&bin)
            .args(["rpc", "--client", "bench", "open"])
            .arg(json!({ "path": p }).to_string())
            .env("LECTERN_SOCKET_DIR", &sock)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    let fp = apps::footprint_bytes(daemon.id());
    let rss = apps::rss_bytes(daemon.id());
    let _ = daemon.kill();
    let _ = daemon.wait();
    for p in &paths {
        let _ = fs::remove_file(p);
    }
    json!({ "docs": 20, "doc_bytes": 1_000_000, "footprint_bytes": fp, "rss_bytes": rss })
}

/// Documents that break naive readers (METHODS §4): measured for open time,
/// heap, the size and time of a window with render ops, and an append.
fn pathological(scratch: &Path) -> Value {
    let mut cases: Vec<(&str, String)> = Vec::new();
    let words = "lorem ipsum dolor sit amet consectetur adipiscing elit sed do ";
    cases.push(("one_10mb_paragraph", words.repeat(10_000_000 / words.len())));
    cases.push(("100k_headings", (0..100_000).map(|i| format!("## Heading {i}\n\n")).collect()));
    cases.push((
        "50k_link_refs",
        (0..50_000).map(|i| format!("See [item {i}][r{i}].\n\n[r{i}]: ./docs/r{i}.md \"Ref {i}\"\n\n")).collect(),
    ));
    cases.push(("unclosed_fence_10mb", format!("```\n{}", "let x = 1; // code line\n".repeat(400_000))));
    cases.push(("deep_nested_list", (0..20_000).map(|i| format!("{}- item {i}\n", "  ".repeat(i % 40))).collect()));
    cases.push(("1m_tasks", (0..1_000_000).map(|i| format!("- [{}] task {i}\n", if i % 3 == 0 { "x" } else { " " })).collect()));
    let mut out = Vec::new();
    for (name, text) in cases {
        let p = scratch.join(format!("{name}.md"));
        fs::write(&p, &text).unwrap();
        let before = live();
        let t = Instant::now();
        let mut doc = Doc::open_with(&p, opts()).unwrap();
        let open_ms = ms(t);
        let heap = live() - before;
        let mid = format!("i:{}", doc.blocks().len() / 2);
        let t = Instant::now();
        let w = api::window(&doc, &WindowArgs { anchor: Anchor::parse(&mid).unwrap(), ops: true, ..Default::default() }).unwrap();
        let win_ms = ms(t);
        let win_bytes = w.to_string().len();
        let t = Instant::now();
        let p2 = api::progress(&doc);
        let progress_ms = ms(t);
        let mut text2 = text.clone();
        text2.push_str("\nappended line\n");
        fs::write(&p, &text2).unwrap();
        let t = Instant::now();
        doc.refresh().unwrap();
        let append_ms = ms(t);
        out.push(json!({
            "case": name, "bytes": text.len(), "blocks": doc.blocks().len(), "open_ms": round(open_ms),
            "heap_bytes": heap, "window_ops_ms": round(win_ms), "window_json_bytes": win_bytes,
            "progress_ms": round(progress_ms), "tasks": p2["total"], "append_refresh_ms": round(append_ms),
        }));
        drop(doc);
        let _ = fs::remove_file(&p);
    }
    json!({ "cases": out })
}

fn write_report(name: &str, title: &str, v: &Value) -> PathBuf {
    let date = apps::today();
    let dir = root().join("docs/bench");
    fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{date}-{name}.md"));
    let body = format!(
        "# {title}\n\n- Date: {date}\n- Machine: {}\n- OS: {}\n- Commit: {}\n- Command: `{}`\n\n```json\n{}\n```\n",
        apps::machine(),
        apps::os(),
        apps::commit(),
        std::env::args().collect::<Vec<_>>().join(" "),
        serde_json::to_string_pretty(v).unwrap()
    );
    fs::write(&p, body).unwrap();
    p
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("core");
    let scratch = std::env::temp_dir().join(format!("lectern-bench-{}", std::process::id()));
    fs::create_dir_all(&scratch).unwrap();
    std::env::set_var("LECTERN_SNAPSHOT_DIR", scratch.join("snap"));
    match cmd {
        "gen" => {
            let sizes = args
                .iter()
                .position(|a| a == "--sizes")
                .and_then(|i| args.get(i + 1))
                .map(|s| s.split(',').filter_map(|x| x.parse().ok()).collect())
                .unwrap_or_else(|| vec![0.1, 1.0, 10.0, 50.0]);
            for mb in sizes {
                println!("{}", corpus_file(mb).display());
            }
        }
        "core" => {
            let full = args.iter().any(|a| a == "--full");
            let sizes: Vec<f64> = if full { vec![0.1, 1.0, 10.0, 50.0] } else { vec![1.0, 10.0] };
            let per: Vec<Value> = sizes.iter().map(|&mb| core_size(mb, &scratch)).collect();
            let v = json!({
                "sizes": per,
                "progress_b12": progress_tokens(&scratch),
                "daemon_b5": if full || args.iter().any(|a| a == "--daemon") { daemon_twenty(&scratch) } else { json!("run with --full or --daemon") },
            });
            println!("{}", serde_json::to_string_pretty(&v).unwrap());
            if !args.iter().any(|a| a == "--no-report") {
                let p = write_report(if full { "core-full" } else { "core-quick" }, "Core budgets", &v);
                eprintln!("report: {}", p.display());
            }
        }
        "pathological" => {
            let v = pathological(&scratch);
            println!("{}", serde_json::to_string_pretty(&v).unwrap());
            let p = write_report("pathological", "Pathological documents", &v);
            eprintln!("report: {}", p.display());
        }
        "app" => {
            let app = args.get(1).expect("app path");
            let files: Vec<PathBuf> = args[2..].iter().map(PathBuf::from).collect();
            let v = apps::measure_files(Path::new(app), &files);
            println!("{}", serde_json::to_string_pretty(&v).unwrap());
            let name = Path::new(app).file_stem().unwrap().to_string_lossy().to_lowercase();
            let p = write_report(&format!("app-{name}"), &format!("Black-box run: {name}"), &v);
            eprintln!("report: {}", p.display());
        }
        "capacity" => {
            let app = args.get(1).expect("app path");
            let max: f64 = args.iter().position(|a| a == "--max").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(200.0);
            let v = apps::capacity(Path::new(app), max, &scratch);
            println!("{}", serde_json::to_string_pretty(&v).unwrap());
            let name = Path::new(app).file_stem().unwrap().to_string_lossy().to_lowercase();
            let p = write_report(&format!("capacity-{name}"), &format!("Capacity ladder: {name}"), &v);
            eprintln!("report: {}", p.display());
        }
        _ => eprintln!("usage: lectern-bench gen|core|app|capacity (see source header)"),
    }
    let _ = fs::remove_dir_all(&scratch);
}
