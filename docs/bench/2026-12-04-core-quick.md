# Core budgets

- Date: 2026-12-04
- Machine: Mac16,1 (Apple M4)
- OS: macOS 15.7.5
- Commit: uncommitted
- Command: `target/release/lectern-bench core --quick --daemon`

```json
{
  "daemon_b5": {
    "doc_bytes": 1000000,
    "docs": 20,
    "footprint_bytes": 5734880,
    "rss_bytes": 28016640
  },
  "progress_b12": {
    "bare": {
      "doc_bytes": 2554,
      "full_read_tokens_est": 638,
      "note": "tokens estimated as characters / 4",
      "progress_json_chars": 519,
      "progress_tokens_est": 129,
      "ratio": 0.2,
      "tasks": 40
    },
    "with_prose": {
      "doc_bytes": 24294,
      "full_read_tokens_est": 6073,
      "note": "tokens estimated as characters / 4",
      "progress_json_chars": 519,
      "progress_tokens_est": 129,
      "ratio": 0.02,
      "tasks": 40
    }
  },
  "sizes": [
    {
      "append_4kb_refresh_ms_median": 0.54,
      "blocks": 3650,
      "bytes": 1000024,
      "bytes_per_block_record": 24,
      "heap_bytes_doc": 87688,
      "heap_mb_per_doc_mb": 0.09,
      "mid_edit_refresh_ms_median": 0.48,
      "open_ms_median": 1.41,
      "search_hits": 355,
      "search_ms_last_10pct": 0.07,
      "size": "1m",
      "window_ms_median": 0.21,
      "window_ops_ms_median": 0.65,
      "window_ops_transient_heap_bytes": 470202
    },
    {
      "append_4kb_refresh_ms_median": 5.39,
      "blocks": 36441,
      "bytes": 10000376,
      "bytes_per_block_record": 24,
      "heap_bytes_doc": 874674,
      "heap_mb_per_doc_mb": 0.09,
      "mid_edit_refresh_ms_median": 4.67,
      "open_ms_median": 12.61,
      "search_hits": 3420,
      "search_ms_last_10pct": 0.62,
      "size": "10m",
      "window_ms_median": 1.04,
      "window_ops_ms_median": 2.26,
      "window_ops_transient_heap_bytes": 598387
    }
  ]
}
```
