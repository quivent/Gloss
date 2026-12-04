# 0001 Snapshots by APFS clone, not a mapping of the live file

**Date:** 2026-12-04 · **Status:** accepted · **Spec:** §4.1

## Context
The spec first said to map the document with `mmap`. Agents rewrite files in place: Claude Code's Write tool and most editors truncate the file and then write it. On macOS, touching a mapped page beyond the new end of a truncated file raises SIGBUS, which kills the process. A live reader would crash exactly when it is needed most.

## Decision
Each version of the file is cloned with `clonefile` into `~/Library/Caches/Lectern/snap/`. The clone is mapped and immediately unlinked. Nobody else can write or truncate it, and the mapping keeps the inode alive. Small files, other volumes and clone failures fall back to a heap read. A clone has no cached pages, so the mapping gets `madvise(SEQUENTIAL, WILLNEED)`.

## Consequences
- A crash is impossible by construction. Memory stays clean and file-backed, so it is not counted in the process's dirty footprint.
- A fresh clone must be read once. Without the read-ahead advice, hashing 10 MB took 14 ms cold. With it, opening the 10 MB corpus fell from 41 ms to 13.8 ms. Measured with `bench/examples/probe.rs`.
- Not tested on non-APFS volumes, where the code takes the heap path.
