# Black-box run: typora

- Date: 2026-12-04
- Machine: Mac16,1 (Apple M4)
- OS: macOS 15.7.5
- Commit: 6ad0cf5
- Command: `target/release/lectern-bench app /Applications/Typora.app bench/corpus/corpus-50m.md`

```json
{
  "app": "/Applications/Typora.app",
  "app_version": "1.14.6",
  "load_average": "{ 7.56 8.89 10.31 }",
  "method": "black box: open -g -n -a (background launch), window list, CPU settle (<= 15 ms CPU per 300 ms over the app and its responsible helpers), footprint summed over the app and the WebKit processes it is responsible for",
  "runs": [
    {
      "alive": true,
      "app_footprint_bytes": 106251848,
      "bytes": 50000145,
      "file": "~/Lectern/bench/corpus/corpus-50m.md",
      "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
      "helper_processes": [
        {
          "footprint_bytes": 160629768,
          "pid": 21622
        },
        {
          "footprint_bytes": 117703568,
          "pid": 21592
        },
        {
          "footprint_bytes": 54231712,
          "pid": 21564
        },
        {
          "footprint_bytes": 27050488,
          "pid": 21703
        }
      ],
      "pid": 21452,
      "settled_ms": 6606,
      "total_footprint_bytes": 459231864,
      "total_rss_bytes": 674103296,
      "window_ms": 728,
      "within_limit": true
    }
  ]
}
```
