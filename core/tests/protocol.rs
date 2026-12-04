//! Golden protocol transcript (METHODS §3): every method and the main errors,
//! against a fixed document. Regenerate deliberately with LECTERN_BLESS=1 and
//! review the diff; clients depend on these shapes.

use lectern_core::doc::OpenOptions;
use lectern_core::rpc::Server;
use serde_json::{json, Value};
use std::fs;

const DOC: &str = "---\ntitle: Golden\nstatus: draft\n---\n\n# Golden\n\nIntro with a [link][spec] and ![chart](missing.png).\n\n## Tasks\n\n- [ ] one\n- [x] two\n\n```rust\nfn main() {}\n```\n\n[spec]: ./SPEC.md\n";

/// Byte offsets into `markdown` shift with the temp folder's length once
/// paths are replaced by `<DIR>`: rewrite them as if the text said `<DIR>`.
fn normalize_offsets(v: &mut Value, path: &str) {
    let Some(md) = v.pointer("/result/markdown").and_then(|m| m.as_str()).map(String::from) else { return };
    let shift = |off: u64| -> u64 {
        let upto = &md.as_bytes()[..(off as usize).min(md.len())];
        let n = upto.windows(path.len()).filter(|w| *w == path.as_bytes()).count() as u64;
        off - n * (path.len() as u64 - "<DIR>".len() as u64)
    };
    if let Some(blocks) = v.pointer_mut("/result/blocks").and_then(|b| b.as_array_mut()) {
        for b in blocks {
            for k in ["at", "end"] {
                if let Some(o) = b.get(k).and_then(|x| x.as_u64()) {
                    b[k] = json!(shift(o));
                }
            }
        }
    }
}

fn normalize(v: &mut Value, path: &str) {
    match v {
        Value::String(s) => {
            if s.contains(path) {
                *s = s.replace(path, "<DIR>");
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| normalize(x, path)),
        Value::Object(o) => o.values_mut().for_each(|x| normalize(x, path)),
        _ => {}
    }
}

#[test]
fn golden_transcript() {
    let base = std::env::var_os("LECTERN_TEST_TMP").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = base.join(format!("lectern-golden-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let dir = fs::canonicalize(&dir).unwrap();
    let file = dir.join("golden.md");
    fs::write(&file, DOC).unwrap();
    let p = file.to_string_lossy().to_string();
    let mut s = Server::new(OpenOptions { seen_store: false });
    let reqs = vec![
        json!({"id":1,"method":"hello"}),
        json!({"id":2,"method":"open","params":{"path":p}}),
        json!({"id":3,"method":"window","params":{"doc":1,"anchor":"top","front_matter":false}}),
        json!({"id":4,"method":"window","params":{"doc":1,"anchor":"i:2","before":0,"after":1,"ops":true}}),
        json!({"id":41,"method":"window","params":{"doc":1,"anchor":"i:2","before":0,"after":0,"file_links":true}}),
        json!({"id":42,"method":"window","params":{"doc":1,"anchor":"top","markdown":false}}),
        json!({"id":5,"method":"outline","params":{"doc":1}}),
        json!({"id":6,"method":"progress","params":{"doc":1}}),
        json!({"id":7,"method":"search","params":{"doc":1,"query":"ONE"}}),
        json!({"id":8,"method":"subscribe","params":{"doc":1}}),
        json!({"id":9,"method":"toggle_task","params":{"doc":1,"block":"b-00000000","item":0,"done":true,"expect_version":1}}),
        json!({"id":10,"method":"toggle_task","params":{"doc":1,"block":"__LIST__","item":0,"done":true,"expect_version":9}}),
        json!({"id":11,"method":"toggle_task","params":{"doc":1,"block":"__LIST__","item":0,"done":true,"expect_version":1}}),
        json!({"id":12,"method":"set_status","params":{"doc":1,"key":"status","value":"done","expect_version":2}}),
        json!({"id":13,"method":"set_status","params":{"doc":1,"key":"title","value":"x","expect_version":3}}),
        json!({"id":14,"method":"refresh","params":{"doc":1}}),
        json!({"id":15,"method":"seen","params":{"doc":1}}),
        json!({"id":16,"method":"window","params":{"doc":1,"anchor":"nowhere"}}),
        json!({"id":17,"method":"open","params":{"path":dir.join("absent.md").to_string_lossy()}}),
        json!({"id":18,"method":"bogus"}),
        json!({"id":19,"method":"close","params":{"doc":1}}),
    ];
    let mut out = Vec::new();
    let mut list_id = String::new();
    for mut r in reqs {
        r["jsonrpc"] = json!("2.0");
        let txt = r.to_string().replace("__LIST__", &list_id);
        let req: Value = serde_json::from_str(&txt).unwrap();
        let (resp, notices) = s.handle(&req, "golden");
        let mut resp = resp.unwrap();
        if req["id"] == 3 {
            list_id = resp["result"]["blocks"].as_array().unwrap().iter().find(|b| b["kind"] == "list").unwrap()["id"].as_str().unwrap().to_string();
        }
        normalize_offsets(&mut resp, &dir.to_string_lossy());
        normalize(&mut resp, &dir.to_string_lossy());
        out.push(json!({"request": req, "response": resp, "notices": notices.iter().map(|n| serde_json::from_str::<Value>(&n.line).unwrap()).collect::<Vec<_>>()}));
    }
    let mut text = String::new();
    for o in &out {
        let mut o = o.clone();
        normalize(&mut o, &dir.to_string_lossy());
        text.push_str(&serde_json::to_string(&o).unwrap());
        text.push('\n');
    }
    let golden = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/protocol/transcript.jsonl");
    if std::env::var_os("LECTERN_BLESS").is_some() || !golden.exists() {
        fs::write(&golden, &text).unwrap();
    } else {
        let want = fs::read_to_string(&golden).unwrap();
        for (i, (a, b)) in text.lines().zip(want.lines()).enumerate() {
            assert_eq!(a, b, "transcript line {} differs (LECTERN_BLESS=1 to accept)", i + 1);
        }
        assert_eq!(text.lines().count(), want.lines().count());
    }
    let _ = fs::remove_dir_all(&dir);
}
