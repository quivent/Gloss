//! Seeded fuzzing of every protocol method (audit 2026-12-04): random and
//! hostile documents (invalid UTF-8, `%` before multi-byte characters, deep
//! nesting, unclosed constructs) and random, wrongly typed parameters.
//! The server turns a panic into E_INTERNAL; any E_INTERNAL is a bug.

use gloss_core::corpus::Rng;
use gloss_core::doc::OpenOptions;
use gloss_core::rpc::Server;
use serde_json::{json, Value};
use std::fs;

const PIECES: &[&[u8]] = &[
    b"# ", b"\n", b"\n\n", b"- [ ] ", b"- [x] ", b"> ", b"```", b"~~~\n", b"| a | b |\n|---|---|\n", b"[l](a%20b.md)",
    b"[x](informe-100%\xc3\xb1.md)", b"![i](img/%e2%9c%93.png)", b"[r]: ./x%.md \"t\n", b"[^1]", b"[^1]: note\n", b"<div>\n",
    b"\xff\xfe", b"\xc3", b"\xe2\x9c", b"%", b"%%", b"[", b"]", b"]:", b"(", b"<", b"&amp;", b"\\", b"*", b"_", b"`", b"\t",
    b"---\n", b"title: t\n", b"===\n", b"1. ", b"    code\n", b"\r\n", b"[a]: <b c.md>\n", b"![](/abs/p.png)", b"x",
];

fn doc(r: &mut Rng) -> Vec<u8> {
    let n = 1 + r.below(120) as usize;
    let mut v = Vec::new();
    for _ in 0..n {
        v.extend_from_slice(r.pick(PIECES));
        if r.below(5) == 0 {
            v.push(r.below(256) as u8);
        }
    }
    v
}

fn junk(r: &mut Rng) -> Value {
    match r.below(9) {
        0 => json!(null),
        1 => json!(-1),
        2 => json!(r.below(1000)),
        3 => json!("b-zzzz"),
        4 => json!("i:99999999999999999999"),
        5 => json!(["b-00000001", 7]),
        6 => json!({"x": 1}),
        7 => json!(u64::MAX),
        _ => json!("o:-5"),
    }
}

#[test]
fn no_request_panics() {
    let base = std::env::var_os("GLOSS_TEST_TMP").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let d = base.join(format!("gloss-fuzz-{}", std::process::id()));
    fs::create_dir_all(&d).unwrap();
    let rounds: u64 = std::env::var("GLOSS_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(300);
    let mut internal = Vec::new();
    for seed in 0..rounds {
        let mut r = Rng::new(seed);
        let p = d.join(format!("f{seed}.md"));
        fs::write(&p, doc(&mut r)).unwrap();
        let mut s = Server::new(OpenOptions { seen_store: false });
        let path = p.to_string_lossy().to_string();
        let open = s.handle(&json!({"jsonrpc":"2.0","id":0,"method":"open","params":{"path":path}}), "f").0.unwrap();
        let ids: Vec<String> = s
            .handle(&json!({"jsonrpc":"2.0","id":0,"method":"window","params":{"doc":1,"markdown":false,"after":500}}), "f")
            .0
            .unwrap()["result"]["blocks"]
            .as_array()
            .map(|a| a.iter().filter_map(|b| b["id"].as_str().map(String::from)).collect())
            .unwrap_or_default();
        let version = open["result"]["version"].as_u64().unwrap_or(1);
        let methods = ["window", "outline", "progress", "search", "block", "refresh", "toggle_task", "set_status", "edit", "seen", "subscribe", "stats"];
        for k in 0..40 {
            let m = *r.pick(&methods);
            let anchor = match r.below(5) {
                0 => json!("top"),
                1 => json!("tail"),
                2 => json!(format!("i:{}", r.below(200))),
                3 => json!(format!("o:{}", r.below(4000))),
                _ => ids.get(r.below(ids.len().max(1) as u64) as usize).map(|x| json!(x)).unwrap_or(json!("top")),
            };
            let block = ids.get(r.below(ids.len().max(1) as u64) as usize).cloned().unwrap_or_default();
            let mut params = json!({
                "doc": 1, "anchor": anchor, "before": r.below(50), "after": r.below(200), "max_bytes": r.below(100_000),
                "ops": r.below(2) == 0, "file_links": r.below(2) == 0, "markdown": r.below(4) != 0, "front_matter": r.below(2) == 0,
                "query": String::from_utf8_lossy(r.pick(PIECES)).to_string(), "limit": r.below(50),
                "block": block, "item": r.below(4), "done": r.below(2) == 0, "expect_version": version,
                "key": *r.pick(&["status", "owner", "title", "updated"]), "value": "v", "depth": r.below(8),
                "fold": ids.iter().filter(|_| r.below(4) == 0).cloned().collect::<Vec<_>>(),
                "text": String::from_utf8_lossy(r.pick(PIECES)).repeat(r.below(4) as usize),
            });
            if m == "edit" && r.below(3) == 0 {
                // Sometimes insert instead of replace: after a block, or at the top.
                let place = if r.below(2) == 0 { json!("top") } else { json!(block.clone()) };
                params.as_object_mut().unwrap().remove("block");
                params["after"] = place;
            }
            if r.below(6) == 0 {
                let keys = ["doc", "anchor", "before", "block", "item", "query", "expect_version", "max_bytes"];
                params[*r.pick(&keys)] = junk(&mut r);
            }
            let (resp, _) = s.handle(&json!({"jsonrpc":"2.0","id":k,"method":m,"params":params}), "f");
            let resp = resp.unwrap();
            assert!(resp.get("result").is_some() || resp.get("error").is_some(), "malformed response {resp}");
            if resp["error"]["code"] == -32603 {
                internal.push(format!("seed {seed} {m} {params}: {}", resp["error"]["message"]));
            }
        }
        let _ = fs::remove_file(&p);
    }
    let _ = fs::remove_dir_all(&d);
    assert!(internal.is_empty(), "{} internal errors, first: {:?}", internal.len(), &internal[..internal.len().min(5)]);
}
