//! Black-box measurement of any Markdown app bundle (METHODS §4): the same
//! procedure for Lectern.app and the Typora reference. Launch with `open`,
//! watch the window list (no Accessibility permission), wait for CPU to
//! settle, sum the footprint of every process the app is responsible for,
//! then terminate what was launched. Refuses an app that is already running,
//! so a person's open session is never touched.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const SETTLE_WINDOW: Duration = Duration::from_millis(300);
const SETTLE_CPU_MS: f64 = 15.0;
const TIMEOUT: Duration = Duration::from_secs(20);
const CAPACITY_LIMIT: Duration = Duration::from_secs(2);

fn sh(cmd: &str, args: &[&str]) -> String {
    Command::new(cmd).args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

pub fn today() -> String {
    sh("date", &["+%Y-%m-%d"]).trim().to_string()
}
pub fn machine() -> String {
    format!("{} ({})", sh("sysctl", &["-n", "hw.model"]).trim(), sh("sysctl", &["-n", "machdep.cpu.brand_string"]).trim())
}
pub fn os() -> String {
    format!("macOS {}", sh("sw_vers", &["-productVersion"]).trim())
}
pub fn commit() -> String {
    let c = sh("git", &["-C", &super::root().to_string_lossy(), "rev-parse", "--short", "HEAD"]);
    if c.trim().is_empty() { "uncommitted".into() } else { c.trim().into() }
}

pub fn footprint_bytes(pid: u32) -> Option<u64> {
    let out = sh("footprint", &["-f", "bytes", "--noCategories", &pid.to_string()]);
    let i = out.find("Footprint:")?;
    out[i + 10..].split_whitespace().next()?.parse().ok()
}

pub fn rss_bytes(pid: u32) -> Option<u64> {
    sh("ps", &["-o", "rss=", "-p", &pid.to_string()]).trim().parse::<u64>().ok().map(|k| k * 1024)
}

fn cpu_ms(pid: u32) -> f64 {
    // "M:SS.ss" or "H:MM:SS"
    let s = sh("ps", &["-o", "cputime=", "-p", &pid.to_string()]);
    let parts: Vec<f64> = s.trim().split(':').filter_map(|x| x.parse().ok()).collect();
    match parts.len() {
        2 => (parts[0] * 60.0 + parts[1]) * 1000.0,
        3 => (parts[0] * 3600.0 + parts[1] * 60.0 + parts[2]) * 1000.0,
        _ => 0.0,
    }
}

fn pids_named(pattern: &str) -> HashSet<u32> {
    sh("pgrep", &["-f", pattern]).lines().filter_map(|l| l.trim().parse().ok()).collect()
}

/// Helper processes macOS holds `pid` responsible for (its WebKit content,
/// GPU and network processes), via the system's responsibility record.
/// Timing-based attribution picked up other apps' WebKit processes.
fn helpers_of(pid: u32) -> HashSet<u32> {
    let candidates: Vec<String> = pids_named("com.apple.WebKit").into_iter().map(|p| p.to_string()).collect();
    if candidates.is_empty() {
        return HashSet::new();
    }
    let tool = super::root().join("target/responsible");
    let args: Vec<&str> = candidates.iter().map(|s| s.as_str()).collect();
    sh(&tool.to_string_lossy(), &args)
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let child: u32 = it.next()?.parse().ok()?;
            let owner: u32 = it.next()?.parse().ok()?;
            (owner == pid && child != pid).then_some(child)
        })
        .collect()
}

fn bundle_exe(app: &Path) -> Option<String> {
    let plist = app.join("Contents/Info.plist");
    let out = sh("defaults", &["read", &plist.to_string_lossy(), "CFBundleExecutable"]);
    let e = out.trim().to_string();
    if e.is_empty() { None } else { Some(e) }
}

fn bundle_version(app: &Path) -> String {
    let plist = app.join("Contents/Info.plist");
    sh("defaults", &["read", &plist.to_string_lossy(), "CFBundleShortVersionString"]).trim().to_string()
}

fn windows(pid: u32) -> usize {
    let helper = super::root().join("target/winwatch");
    let out = sh(&helper.to_string_lossy(), &[&pid.to_string()]);
    out.split_whitespace().nth(1).and_then(|n| n.parse().ok()).unwrap_or(0)
}

pub struct Run {
    pub json: Value,
}

/// One launch of `app` on `file`.
pub fn run_once(app: &Path, file: &Path, limit: Duration) -> Run {
    // `open -a` and the process match both need absolute paths.
    let app_abs = std::fs::canonicalize(app).unwrap_or(app.to_path_buf());
    let app = app_abs.as_path();
    let file_abs = std::fs::canonicalize(file).unwrap_or(file.to_path_buf());
    let file = file_abs.as_path();
    let exe = bundle_exe(app).unwrap_or_default();
    let exe_path = format!("{}/Contents/MacOS/{}", app.display(), exe);
    if !pids_named(&exe_path).is_empty() {
        return Run { json: json!({ "refused": format!("{} is already running; close it first", app.display()) }) };
    }
    let t0 = Instant::now();
    // -g: launched in the background, never taking the person's focus.
    let st = Command::new("open").arg("-g").arg("-n").arg("-a").arg(app).arg(file).status();
    if !matches!(st, Ok(s) if s.success()) {
        return Run { json: json!({ "error": "open failed" }) };
    }
    // the app's own pid
    let mut pid = None;
    while t0.elapsed() < TIMEOUT {
        if let Some(p) = pids_named(&exe_path).into_iter().next() {
            pid = Some(p);
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let Some(pid) = pid else {
        return Run { json: json!({ "error": "no process appeared" }) };
    };
    let mut t_window = None;
    let mut t_settled = None;
    let mut helpers: HashSet<u32> = HashSet::new();
    let mut last_cpu = 0.0;
    let mut quiet_since: Option<Instant> = None;
    while t0.elapsed() < TIMEOUT {
        if t_window.is_none() && windows(pid) > 0 {
            t_window = Some(t0.elapsed());
        }
        helpers = helpers_of(pid);
        let cpu: f64 = cpu_ms(pid) + helpers.iter().map(|&h| cpu_ms(h)).sum::<f64>();
        if t_window.is_some() {
            if cpu - last_cpu <= SETTLE_CPU_MS * 0.25 {
                let q = *quiet_since.get_or_insert_with(Instant::now);
                if q.elapsed() >= SETTLE_WINDOW {
                    t_settled = Some(t0.elapsed() - SETTLE_WINDOW);
                    break;
                }
            } else {
                quiet_since = None;
            }
        }
        last_cpu = cpu;
        std::thread::sleep(Duration::from_millis(50));
    }
    let alive = rss_bytes(pid).is_some();
    let app_fp = footprint_bytes(pid);
    let helper_fp: Vec<Value> = helpers.iter().map(|&h| json!({ "pid": h, "footprint_bytes": footprint_bytes(h) })).collect();
    let total: u64 = app_fp.unwrap_or(0) + helpers.iter().filter_map(|&h| footprint_bytes(h)).sum::<u64>();
    let rss_total: u64 = rss_bytes(pid).unwrap_or(0) + helpers.iter().filter_map(|&h| rss_bytes(h)).sum::<u64>();
    // Terminate what we launched (signals need no Automation permission).
    let _ = Command::new("kill").arg(pid.to_string()).status();
    std::thread::sleep(Duration::from_millis(500));
    if rss_bytes(pid).is_some() {
        let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
    }
    let ok = alive && t_settled.map(|t| t <= limit).unwrap_or(false);
    Run {
        json: json!({
            "file": file.display().to_string(),
            "bytes": std::fs::metadata(file).map(|m| m.len()).unwrap_or(0),
            "pid": pid,
            "window_ms": t_window.map(|t| t.as_millis() as u64),
            "settled_ms": t_settled.map(|t| t.as_millis() as u64),
            "alive": alive,
            "app_footprint_bytes": app_fp,
            "helper_processes": helper_fp,
            "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
            "total_footprint_bytes": total,
            "total_rss_bytes": rss_total,
            "within_limit": ok,
        }),
    }
}

pub fn measure_files(app: &Path, files: &[PathBuf]) -> Value {
    let runs: Vec<Value> = files.iter().map(|f| run_once(app, f, TIMEOUT).json).collect();
    json!({
        "load_average": sh("sysctl", &["-n", "vm.loadavg"]).trim().to_string(),
        "app": app.display().to_string(),
        "app_version": bundle_version(app),
        "method": "black box: open -g -n -a (background launch), window list, CPU settle (<= 15 ms CPU per 300 ms over the app and its responsible helpers), footprint summed over the app and the WebKit processes it is responsible for",
        "runs": runs,
    })
}

/// B14: the largest corpus file that settles within 2 s. Each file is
/// generated, measured and deleted, so the disk holds one at a time.
pub fn capacity(app: &Path, max_mb: f64, scratch: &Path) -> Value {
    let ladder = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0];
    let mut steps = Vec::new();
    let mut largest_ok = 0.0;
    for &mb in ladder.iter().filter(|&&m| m <= max_mb) {
        // Never let a test file take the disk below 6 GiB free.
        let free_kb: u64 = sh("df", &["-k", &scratch.to_string_lossy()]).lines().nth(1).and_then(|l| l.split_whitespace().nth(3)).and_then(|v| v.parse().ok()).unwrap_or(0);
        if free_kb * 1024 < (mb * 1e6) as u64 + (6u64 << 30) {
            steps.push(json!({ "mb": mb, "ok": false, "skipped": format!("disk: {} GiB free", free_kb >> 20) }));
            break;
        }
        let p = scratch.join(format!("cap-{}.md", super::label(mb)));
        std::fs::write(&p, lectern_core::corpus::document(42, (mb * 1e6) as usize)).unwrap();
        // Launch timing is noisy on a busy machine: three launches per step,
        // and the step passes on the median settle time.
        let runs: Vec<Run> = (0..3).map(|_| run_once(app, &p, CAPACITY_LIMIT)).collect();
        let _ = std::fs::remove_file(&p);
        let refused = runs.iter().any(|r| r.json.get("refused").is_some());
        let mut settled: Vec<u64> = runs.iter().map(|r| r.json["settled_ms"].as_u64().unwrap_or(u64::MAX)).collect();
        settled.sort_unstable();
        let median = settled[1];
        let ok = !refused && runs.iter().all(|r| r.json["alive"] == true) && median <= CAPACITY_LIMIT.as_millis() as u64;
        steps.push(json!({
            "mb": mb, "ok": ok, "settled_ms_median": median, "settled_ms_all": settled,
            "run": runs.into_iter().nth(1).map(|r| r.json),
        }));
        if refused || !ok {
            break;
        }
        largest_ok = mb;
    }
    json!({
        "app": app.display().to_string(),
        "app_version": bundle_version(app),
        "limit_ms": CAPACITY_LIMIT.as_millis() as u64,
        "largest_ok_mb": largest_ok,
        "steps": steps,
        "rule": "a step passes when the median of 3 background launches settles within the limit",
        "load_average": sh("sysctl", &["-n", "vm.loadavg"]).trim().to_string(),
    })
}
