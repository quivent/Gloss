# Pathological documents

- Date: 2026-12-04
- Machine: Mac16,1 (Apple M4)
- OS: macOS 15.7.5
- Commit: uncommitted
- Command: `target/release/lectern-bench pathological`

```json
{
  "cases": [
    {
      "append_refresh_ms": 7.2,
      "blocks": 303,
      "bytes": 9999980,
      "case": "one_10mb_paragraph",
      "heap_bytes": 7532,
      "open_ms": 7.98,
      "progress_ms": 0.0,
      "tasks": 0,
      "window_json_bytes": 65791,
      "window_ops_ms": 0.18
    },
    {
      "append_refresh_ms": 1.11,
      "blocks": 100001,
      "bytes": 1788890,
      "case": "100k_headings",
      "heap_bytes": 2400178,
      "open_ms": 3.8,
      "progress_ms": 4.23,
      "tasks": 0,
      "window_json_bytes": 12250,
      "window_ops_ms": 0.12
    },
    {
      "append_refresh_ms": 2.18,
      "blocks": 100001,
      "bytes": 3294450,
      "case": "50k_link_refs",
      "heap_bytes": 2400178,
      "open_ms": 7.18,
      "progress_ms": 0.09,
      "tasks": 0,
      "window_json_bytes": 15001,
      "window_ops_ms": 4.65
    },
    {
      "append_refresh_ms": 10.95,
      "blocks": 293,
      "bytes": 9600004,
      "case": "unclosed_fence_10mb",
      "heap_bytes": 7222,
      "open_ms": 9.42,
      "progress_ms": 0.0,
      "tasks": 0,
      "window_json_bytes": 68553,
      "window_ops_ms": 0.1
    },
    {
      "append_refresh_ms": 2.54,
      "blocks": 32,
      "bytes": 1028890,
      "case": "deep_nested_list",
      "heap_bytes": 928,
      "open_ms": 2.54,
      "progress_ms": 0.0,
      "tasks": 0,
      "window_json_bytes": 79182,
      "window_ops_ms": 0.47
    },
    {
      "append_refresh_ms": 42.86,
      "blocks": 547,
      "bytes": 17888890,
      "case": "1m_tasks",
      "heap_bytes": 13272,
      "open_ms": 33.22,
      "progress_ms": 14.96,
      "tasks": 1000000,
      "window_json_bytes": 153327,
      "window_ops_ms": 0.91
    }
  ]
}
```
