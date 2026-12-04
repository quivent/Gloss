# Capacity ladder: lectern

- Date: 2026-12-04
- Machine: Mac16,1 (Apple M4)
- OS: macOS 15.7.5
- Commit: uncommitted
- Command: `target/release/lectern-bench capacity mac/Lectern.app --max 100`

```json
{
  "app": "mac/Lectern.app",
  "app_version": "",
  "largest_ok_mb": 100.0,
  "limit_ms": 2000,
  "load_average": "{ 32.18 26.33 22.27 }",
  "rule": "a step passes when the median of 3 background launches settles within the limit",
  "steps": [
    {
      "mb": 1.0,
      "ok": true,
      "run": {
        "alive": true,
        "app_footprint_bytes": 21726264,
        "bytes": 1000024,
        "file": "/private/var/folders/jr/v0r5p12d4wd23287rz1r_bl00000gn/T/lectern-bench-5923/cap-1m.md",
        "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
        "helper_processes": [],
        "pid": 7104,
        "settled_ms": 687,
        "total_footprint_bytes": 21726264,
        "total_rss_bytes": 73826304,
        "window_ms": 506
      },
      "settled_ms_all": [
        687,
        823,
        2393
      ],
      "settled_ms_median": 823
    },
    {
      "mb": 2.0,
      "ok": true,
      "run": {
        "alive": true,
        "app_footprint_bytes": 21578904,
        "bytes": 2000014,
        "file": "/private/var/folders/jr/v0r5p12d4wd23287rz1r_bl00000gn/T/lectern-bench-5923/cap-2m.md",
        "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
        "helper_processes": [],
        "pid": 8956,
        "settled_ms": 743,
        "total_footprint_bytes": 21578904,
        "total_rss_bytes": 74678272,
        "window_ms": 443
      },
      "settled_ms_all": [
        654,
        743,
        1015
      ],
      "settled_ms_median": 743
    },
    {
      "mb": 5.0,
      "ok": true,
      "run": {
        "alive": true,
        "app_footprint_bytes": 23020600,
        "bytes": 5000129,
        "file": "/private/var/folders/jr/v0r5p12d4wd23287rz1r_bl00000gn/T/lectern-bench-5923/cap-5m.md",
        "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
        "helper_processes": [],
        "pid": 10930,
        "settled_ms": 1110,
        "total_footprint_bytes": 23020600,
        "total_rss_bytes": 85508096,
        "window_ms": 727
      },
      "settled_ms_all": [
        720,
        1110,
        1942
      ],
      "settled_ms_median": 1110
    },
    {
      "mb": 10.0,
      "ok": true,
      "run": {
        "alive": true,
        "app_footprint_bytes": 22955136,
        "bytes": 10000376,
        "file": "/private/var/folders/jr/v0r5p12d4wd23287rz1r_bl00000gn/T/lectern-bench-5923/cap-10m.md",
        "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
        "helper_processes": [],
        "pid": 12600,
        "settled_ms": 916,
        "total_footprint_bytes": 22955136,
        "total_rss_bytes": 84770816,
        "window_ms": 511
      },
      "settled_ms_all": [
        916,
        969,
        1101
      ],
      "settled_ms_median": 969
    },
    {
      "mb": 20.0,
      "ok": true,
      "run": {
        "alive": true,
        "app_footprint_bytes": 27345928,
        "bytes": 20000209,
        "file": "/private/var/folders/jr/v0r5p12d4wd23287rz1r_bl00000gn/T/lectern-bench-5923/cap-20m.md",
        "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
        "helper_processes": [],
        "pid": 14540,
        "settled_ms": 806,
        "total_footprint_bytes": 27345928,
        "total_rss_bytes": 93274112,
        "window_ms": 434
      },
      "settled_ms_all": [
        806,
        964,
        979
      ],
      "settled_ms_median": 964
    },
    {
      "mb": 50.0,
      "ok": true,
      "run": {
        "alive": true,
        "app_footprint_bytes": 30590080,
        "bytes": 50000145,
        "file": "/private/var/folders/jr/v0r5p12d4wd23287rz1r_bl00000gn/T/lectern-bench-5923/cap-50m.md",
        "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
        "helper_processes": [],
        "pid": 16450,
        "settled_ms": 849,
        "total_footprint_bytes": 30590080,
        "total_rss_bytes": 128139264,
        "window_ms": 612
      },
      "settled_ms_all": [
        849,
        1139,
        1203
      ],
      "settled_ms_median": 1139
    },
    {
      "mb": 100.0,
      "ok": true,
      "run": {
        "alive": true,
        "app_footprint_bytes": 38798464,
        "bytes": 100000098,
        "file": "/private/var/folders/jr/v0r5p12d4wd23287rz1r_bl00000gn/T/lectern-bench-5923/cap-100m.md",
        "helper_attribution": "WebKit processes macOS holds the app responsible for (responsibility_get_pid_responsible_for_pid)",
        "helper_processes": [],
        "pid": 18420,
        "settled_ms": 3521,
        "total_footprint_bytes": 38798464,
        "total_rss_bytes": 184729600,
        "window_ms": 2149
      },
      "settled_ms_all": [
        1385,
        1883,
        3521
      ],
      "settled_ms_median": 1883
    }
  ]
}
```
