# Black-box run: lectern

- Date: 2026-12-04
- Machine: Mac16,1 (Apple M4)
- OS: macOS 15.7.5
- Commit: 6ad0cf5
- Command: `target/release/lectern-bench app /private/tmp/claude-501/s/800782766031/scratchpad/benchapp/Lectern.app bench/corpus/corpus-50m.md`

```json
{
  "app": "/private/tmp/claude-501/s/800782766031/scratchpad/benchapp/Lectern.app",
  "app_version": "0.1",
  "load_average": "{ 7.43 8.84 10.29 }",
  "method": "black box: open -g -n -a (background launch), window list, CPU settle (<= 15 ms CPU per 300 ms over the app and its responsible helpers), footprint summed over the app and the WebKit processes it is responsible for",
  "runs": [
    {
      "alive": true,
      "app_footprint_bytes": 31900776,
      "bytes": 50000145,
      "file": "~/Lectern/bench/corpus/corpus-50m.md",
      "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
      "helper_processes": [],
      "pid": 29457,
      "settled_ms": 1160,
      "total_footprint_bytes": 31900776,
      "total_rss_bytes": 136855552,
      "window_ms": 681,
      "within_limit": true
    }
  ]
}
```
