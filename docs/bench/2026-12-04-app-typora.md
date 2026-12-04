# Black-box run: typora

- Date: 2026-12-04
- Machine: Mac16,1 (Apple M4)
- OS: macOS 15.7.5
- Commit: uncommitted
- Command: `target/release/lectern-bench app /Applications/Typora.app bench/corpus/corpus-1m.md bench/corpus/corpus-10m.md bench/corpus/corpus-50m.md`

```json
{
  "app": "/Applications/Typora.app",
  "app_version": "1.14.6",
  "method": "black box: open -g -n -a (background launch), window list, CPU settle (<= 15 ms CPU per 300 ms over the app and its responsible helpers), footprint summed over the app and the WebKit processes it is responsible for",
  "runs": [
    {
      "alive": true,
      "app_footprint_bytes": 31900752,
      "bytes": 1000024,
      "file": "~/Lectern/bench/corpus/corpus-1m.md",
      "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
      "helper_processes": [
        {
          "footprint_bytes": 530892072,
          "pid": 50330
        },
        {
          "footprint_bytes": 23364208,
          "pid": 50271
        },
        {
          "footprint_bytes": 16482856,
          "pid": 50340
        }
      ],
      "pid": 50128,
      "settled_ms": 14362,
      "total_footprint_bytes": 602934800,
      "total_rss_bytes": 226705408,
      "window_ms": 3244
    },
    {
      "alive": true,
      "app_footprint_bytes": 50922672,
      "bytes": 10000376,
      "file": "~/Lectern/bench/corpus/corpus-10m.md",
      "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
      "helper_processes": [
        {
          "footprint_bytes": 17007096,
          "pid": 53711
        },
        {
          "footprint_bytes": 21693040,
          "pid": 53615
        },
        {
          "footprint_bytes": 115344248,
          "pid": 53682
        }
      ],
      "pid": 53491,
      "settled_ms": 5536,
      "total_footprint_bytes": 204590224,
      "total_rss_bytes": 154959872,
      "window_ms": 1632
    },
    {
      "alive": true,
      "app_footprint_bytes": 87983640,
      "bytes": 50000145,
      "file": "~/Lectern/bench/corpus/corpus-50m.md",
      "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
      "helper_processes": [
        {
          "footprint_bytes": 17007096,
          "pid": 55720
        },
        {
          "footprint_bytes": 29655688,
          "pid": 55666
        },
        {
          "footprint_bytes": 155518008,
          "pid": 55692
        }
      ],
      "pid": 55597,
      "settled_ms": 7697,
      "total_footprint_bytes": 282758864,
      "total_rss_bytes": 274563072,
      "window_ms": 1779
    }
  ]
}
```
