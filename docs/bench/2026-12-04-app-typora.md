# Black-box run: typora

- Date: 2026-12-04
- Machine: Mac16,1 (Apple M4)
- OS: macOS 15.7.5
- Commit: 312a10e
- Command: `target/release/lectern-bench app /Applications/Typora.app bench/corpus/corpus-1m.md`

```json
{
  "app": "/Applications/Typora.app",
  "app_version": "1.14.6",
  "load_average": "{ 14.90 18.07 20.68 }",
  "method": "black box: open -g -n -a (background launch), window list, CPU settle (<= 15 ms CPU per 300 ms over the app and its responsible helpers), footprint summed over the app and the WebKit processes it is responsible for",
  "runs": [
    {
      "alive": true,
      "app_footprint_bytes": 57361584,
      "bytes": 1000024,
      "file": "~/Lectern/bench/corpus/corpus-1m.md",
      "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
      "helper_processes": [
        {
          "footprint_bytes": 114738088,
          "pid": 78460
        },
        {
          "footprint_bytes": 585499968,
          "pid": 78517
        },
        {
          "footprint_bytes": 81117808,
          "pid": 78431
        },
        {
          "footprint_bytes": 26640888,
          "pid": 78518
        }
      ],
      "pid": 78347,
      "settled_ms": 4877,
      "total_footprint_bytes": 811291136,
      "total_rss_bytes": 949583872,
      "window_ms": 463,
      "within_limit": true
    }
  ]
}
```
