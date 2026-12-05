//! `gloss`: command-line reader, daemon and protocol client.

mod daemon;
mod hub;
mod web;

use gloss_core::api::{self, WindowArgs};
use gloss_core::doc::{Anchor, Doc, OpenOptions};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "gloss: a memory-lean, live Markdown reader

usage:
  gloss outline <file> [--depth N] [--json]   heading tree with task roll-ups
  gloss progress <file> [--json]              task progress, per section
  gloss cat <file> [--anchor A] [--blocks N]  print a window of the document
  gloss search <file> <query> [--limit N]     find text (ASCII case-insensitive)
  gloss stats <file>                          index size and blocks
  gloss open <file|folder> [--anchor A]       open in Gloss.app (at b-<id>, h:<slug>, i:<row>)
  gloss thumb <image> [--columns N]           PNG thumbnail for the terminal pane
  gloss seen --clear [<file>]                 forget change marks
  gloss rpc [--client ID] <method> [json]     one request through the daemon
  gloss subscribe --client ID                 stream a client's notifications
  gloss serve --stdio                         JSON-RPC on stdin/stdout
  gloss daemon                                run the daemon in the foreground
  gloss web [--port 4563] [--ui DIR]          serve Gloss for the Vision browser on 127.0.0.1
  gloss socket-path                           where this build's daemon listens
  gloss --version";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("gloss: {e}");
            ExitCode::from(1)
        }
    }
}

fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn opt<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}

/// Positional arguments (not flags or flag values).
fn positional(args: &[String], with_values: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if with_values.contains(&a.as_str()) {
            i += 2;
            continue;
        }
        if a.starts_with("--") {
            i += 1;
            continue;
        }
        out.push(a.clone());
        i += 1;
    }
    out
}

fn open_doc(p: &str) -> Result<Doc, Box<dyn std::error::Error>> {
    Ok(Doc::open_with(Path::new(p), OpenOptions { seen_store: false })?)
}

fn run(args: &[String]) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let Some(cmd) = args.first() else {
        println!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    };
    let rest = &args[1..];
    match cmd.as_str() {
        "--version" | "-V" | "version" => {
            println!("gloss {} (protocol {})", env!("CARGO_PKG_VERSION"), api::PROTOCOL);
        }
        "--help" | "-h" | "help" => println!("{USAGE}"),
        "outline" => {
            let pos = positional(rest, &["--depth"]);
            let doc = open_doc(pos.first().ok_or("outline needs a file")?)?;
            let depth = opt(rest, "--depth").and_then(|d| d.parse().ok()).unwrap_or(6u8);
            if flag(rest, "--json") {
                println!("{}", api::outline(&doc, depth));
            } else {
                for h in doc.outline(depth) {
                    let indent = "  ".repeat(h.level.saturating_sub(1) as usize);
                    let tasks = if h.total > 0 { format!("  {}/{}", h.done, h.total) } else { String::new() };
                    println!("{indent}{}{tasks}", h.text);
                }
            }
        }
        "progress" => {
            let pos = positional(rest, &[]);
            let doc = open_doc(pos.first().ok_or("progress needs a file")?)?;
            let p = api::progress(&doc);
            if flag(rest, "--json") {
                println!("{p}");
            } else {
                println!("{}/{} tasks done", p["done"], p["total"]);
                for s in p["sections"].as_array().unwrap() {
                    let indent = "  ".repeat(s["level"].as_u64().unwrap_or(1).saturating_sub(1) as usize);
                    println!("{indent}{}  {}/{}", s["heading"].as_str().unwrap_or(""), s["done"], s["total"]);
                }
            }
        }
        "cat" => {
            let pos = positional(rest, &["--anchor", "--blocks", "--before"]);
            let doc = open_doc(pos.first().ok_or("cat needs a file")?)?;
            let anchor = Anchor::parse(opt(rest, "--anchor").unwrap_or("top"))?;
            let after = opt(rest, "--blocks").and_then(|v| v.parse().ok()).unwrap_or(40usize);
            let before = opt(rest, "--before").and_then(|v| v.parse().ok()).unwrap_or(0usize);
            let w = api::window(&doc, &WindowArgs { anchor, before, after, max_bytes: 1 << 20, ..Default::default() })?;
            if flag(rest, "--json") {
                println!("{w}");
            } else {
                print!("{}", w["markdown"].as_str().unwrap_or(""));
                println!();
            }
        }
        "search" => {
            let pos = positional(rest, &["--limit"]);
            let doc = open_doc(pos.first().ok_or("search needs a file")?)?;
            let q = pos.get(1).ok_or("search needs a query")?;
            let limit = opt(rest, "--limit").and_then(|v| v.parse().ok()).unwrap_or(20usize);
            let (hits, _) = doc.search(q, limit, 0);
            for (bi, off) in hits {
                let b = doc.blocks()[bi];
                let bytes = doc.block_bytes(&b);
                let line_no = doc.source()[..b.offset as usize + off].iter().filter(|&&c| c == b'\n').count() + 1;
                let ls = bytes[..off].iter().rposition(|&c| c == b'\n').map(|i| i + 1).unwrap_or(0);
                let le = bytes[off..].iter().position(|&c| c == b'\n').map(|i| off + i).unwrap_or(bytes.len());
                println!("{line_no}: {}", String::from_utf8_lossy(&bytes[ls..le]).trim());
            }
        }
        "stats" => {
            let pos = positional(rest, &[]);
            let path = pos.first().ok_or("stats needs a file")?;
            let t = std::time::Instant::now();
            let doc = open_doc(path)?;
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            println!(
                "{}",
                json!({
                    "bytes": doc.source().len(),
                    "blocks": doc.blocks().len(),
                    "index_bytes": doc.index_bytes(),
                    "bytes_per_block": std::mem::size_of::<gloss_core::Block>(),
                    "mapped": doc.is_mapped(),
                    "open_ms": (ms * 100.0).round() / 100.0,
                })
            );
        }
        "open" => {
            let pos = positional(rest, &["--anchor"]);
            let p = pos.first().ok_or("open needs a file or folder")?;
            let abs = std::fs::canonicalize(p)?;
            // With an anchor, go through the app's URL scheme so it opens at that place.
            let st = match opt(rest, "--anchor") {
                Some(a) => {
                    let enc = |s: &str| -> String {
                        s.bytes()
                            .map(|b| if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
                            .collect()
                    };
                    let url = format!("gloss://open?path={}&anchor={}", enc(&abs.to_string_lossy()), enc(a));
                    std::process::Command::new("open").arg(url).status()?
                }
                None => std::process::Command::new("open").args(["-b", "local.jay.gloss"]).arg(&abs).status()?,
            };
            if !st.success() {
                return Err("Gloss.app is not installed (build it with mac/build.sh)".into());
            }
        }
        "thumb" => {
            let pos = positional(rest, &["--columns"]);
            let src = std::fs::canonicalize(pos.first().ok_or("thumb needs an image")?)?;
            let cols: u32 = opt(rest, "--columns").and_then(|v| v.parse().ok()).unwrap_or(60);
            println!("{}", thumb(&src, cols)?.display());
        }
        "seen" => {
            if !flag(rest, "--clear") {
                return Err("usage: gloss seen --clear [<file>]".into());
            }
            let pos = positional(rest, &[]);
            let n = match pos.first() {
                Some(p) => gloss_core::seen::clear(Some(&std::fs::canonicalize(p)?))?,
                None => gloss_core::seen::clear(None)?,
            };
            println!("cleared {n}");
        }
        "rpc" => {
            let client = opt(rest, "--client").unwrap_or("").to_string();
            let pos = positional(rest, &["--client"]);
            let method = pos.first().ok_or("rpc needs a method")?;
            let params: Value = match pos.get(1) {
                Some(p) => serde_json::from_str(p)?,
                None => json!({}),
            };
            let resp = daemon::rpc(method, params, &client)?;
            if let Some(r) = resp.get("result") {
                println!("{r}");
            } else {
                eprintln!("{}", resp.get("error").cloned().unwrap_or(resp.clone()));
                return Ok(ExitCode::from(2));
            }
        }
        "subscribe" => {
            let client = opt(rest, "--client").ok_or("subscribe needs --client ID")?;
            daemon::subscribe(client)?;
        }
        "serve" => {
            if !flag(rest, "--stdio") {
                return Err("usage: gloss serve --stdio".into());
            }
            daemon::run_stdio()?;
        }
        "daemon" => daemon::run_daemon()?,
        "web" => {
            let port = opt(rest, "--port").and_then(|p| p.parse().ok()).unwrap_or(4563u16);
            let ui = opt(rest, "--ui")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("GLOSS_WEB_UI").map(PathBuf::from))
                .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../web"));
            web::run(port, ui)?;
        }
        "socket-path" => println!("{}", daemon::socket_path().display()),
        _ => {
            eprintln!("{USAGE}");
            return Ok(ExitCode::from(64));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// A PNG thumbnail about `cols` terminal cells wide (8 px a cell), made with
/// the system's `sips`, cached by path, mtime and size; cache kept to 128 MB.
fn thumb(src: &Path, cols: u32) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let meta = std::fs::metadata(src)?;
    let px = (cols.clamp(4, 255) * 8).min(2048);
    let key = format!("{}|{:?}|{}", src.display(), meta.modified()?, px);
    let h = xxhash(&key);
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = home.join("Library/Caches/Gloss/thumbs");
    std::fs::create_dir_all(&dir)?;
    let out = dir.join(format!("{h:016x}.png"));
    if !out.exists() {
        let st = std::process::Command::new("sips")
            .args(["-s", "format", "png", "-Z", &px.to_string()])
            .arg(src)
            .arg("--out")
            .arg(&out)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()?;
        if !st.success() {
            return Err("sips could not convert the image".into());
        }
        prune_dir(&dir, 128 << 20);
    }
    Ok(out)
}

fn xxhash(s: &str) -> u64 {
    // FNV-1a is enough for a cache key.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn prune_dir(dir: &Path, max: u64) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut v: Vec<(std::time::SystemTime, u64, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = v.iter().map(|x| x.1).sum();
    if total <= max {
        return;
    }
    v.sort_by_key(|x| x.0);
    for (_, len, p) in v {
        if total <= max {
            break;
        }
        if std::fs::remove_file(&p).is_ok() {
            total -= len;
        }
    }
}
