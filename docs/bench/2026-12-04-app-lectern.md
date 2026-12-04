# Black-box run: lectern

- Date: 2026-12-04
- Machine: Mac16,1 (Apple M4)
- OS: macOS 15.7.5
- Commit: 312a10e
- Command: `target/release/lectern-bench app /private/tmp/claude-501/s/800782766031/scratchpad/benchapp/Lectern.app bench/corpus/corpus-1m.md`

```json
{
  "app": "/private/tmp/claude-501/s/800782766031/scratchpad/benchapp/Lectern.app",
  "app_version": "0.1",
  "load_average": "{ 14.90 18.07 20.68 }",
  "method": "black box: open -g -n -a (background launch), window list, CPU settle (<= 15 ms CPU per 300 ms over the app and its responsible helpers), footprint summed over the app and the WebKit processes it is responsible for",
  "runs": [
    {
      "alive": true,
      "app_footprint_bytes": 26543184,
      "bytes": 1000024,
      "file": "~/Lectern/bench/corpus/corpus-1m.md",
      "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
      "helper_processes": [],
      "pid": 85953,
      "settled_ms": 1606,
      "total_footprint_bytes": 26543184,
      "total_rss_bytes": 91176960,
      "window_ms": 490,
      "within_limit": true
    }
  ]
}
```
