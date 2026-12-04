# Black-box run: lectern

- Date: 2026-12-04
- Machine: Mac16,1 (Apple M4)
- OS: macOS 15.7.5
- Commit: uncommitted
- Command: `target/release/lectern-bench app mac/Lectern.app bench/corpus/corpus-1m.md bench/corpus/corpus-10m.md bench/corpus/corpus-50m.md`

```json
{
  "app": "mac/Lectern.app",
  "app_version": "",
  "method": "black box: open -g -n -a (background launch), window list, CPU settle (<= 15 ms CPU per 300 ms over the app and its responsible helpers), footprint summed over the app and the WebKit processes it is responsible for",
  "runs": [
    {
      "alive": true,
      "app_footprint_bytes": 22053992,
      "bytes": 1000024,
      "file": "~/Lectern/bench/corpus/corpus-1m.md",
      "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
      "helper_processes": [],
      "pid": 62845,
      "settled_ms": 1373,
      "total_footprint_bytes": 22053992,
      "total_rss_bytes": 79872000,
      "window_ms": 949
    },
    {
      "alive": true,
      "app_footprint_bytes": 23823416,
      "bytes": 10000376,
      "file": "~/Lectern/bench/corpus/corpus-10m.md",
      "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
      "helper_processes": [],
      "pid": 63358,
      "settled_ms": 1102,
      "total_footprint_bytes": 23823416,
      "total_rss_bytes": 90357760,
      "window_ms": 691
    },
    {
      "alive": true,
      "app_footprint_bytes": 31196264,
      "bytes": 50000145,
      "file": "~/Lectern/bench/corpus/corpus-50m.md",
      "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
      "helper_processes": [],
      "pid": 63936,
      "settled_ms": 2376,
      "total_footprint_bytes": 31196264,
      "total_rss_bytes": 118521856,
      "window_ms": 1009
    }
  ]
}
```
