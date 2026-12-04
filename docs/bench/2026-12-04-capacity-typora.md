# Capacity ladder: typora

- Date: 2026-12-04
- Machine: Mac16,1 (Apple M4)
- OS: macOS 15.7.5
- Commit: uncommitted
- Command: `target/release/lectern-bench capacity /Applications/Typora.app --max 100`

```json
{
  "app": "/Applications/Typora.app",
  "app_version": "1.14.6",
  "largest_ok_mb": 0.0,
  "limit_ms": 2000,
  "not_measured": "scrolling and in-app search need Accessibility permission for scripted input; not run",
  "steps": [
    {
      "mb": 1.0,
      "ok": false,
      "run": {
        "alive": true,
        "app_footprint_bytes": 31884416,
        "bytes": 1000024,
        "file": "/private/var/folders/jr/v0r5p12d4wd23287rz1r_bl00000gn/T/lectern-bench-59107/cap-1m.md",
        "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
        "helper_processes": [
          {
            "footprint_bytes": 24134256,
            "pid": 59298
          },
          {
            "footprint_bytes": 582616360,
            "pid": 59360
          },
          {
            "footprint_bytes": 16761336,
            "pid": 59934
          }
        ],
        "pid": 59213,
        "settled_ms": 8720,
        "total_footprint_bytes": 655150608,
        "total_rss_bytes": 133382144,
        "window_ms": 2584
      }
    }
  ]
}
```
