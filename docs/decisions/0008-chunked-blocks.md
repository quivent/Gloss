# 0008 Oversized blocks are chunked in the index

**Date:** 2026-12-04 · **Status:** accepted · **Spec:** §4.2, §4.4 · **Evidence:** `docs/bench/2026-12-04-pathological.md`

## Context
A window always includes its anchor block, and a frontend renders blocks whole. The pathological documents showed what that means:
- one 10 MB paragraph or an unclosed 10 MB fence produced 20 MB of window JSON;
- a 1-million-item task list produced 86 MB in 776 ms;
- in Lectern.app, an unchunked 300,000-task list took 15 s to open and 442 MB.

## Decision
The scanner splits blocks over `CHUNK` bytes (32 KB; lists 8 KB, since a list row costs more to lay out per byte) into chunks:
- **Where:** lists split at top-level item starts, other kinds at line starts, and a giant single line at whitespace (or on a character boundary). Headings, breaks and front matter are never split.
- **Flag:** every chunk after the first carries `F_CONT`. Each chunk has its own hash, ID and task counts.
- **Refresh:** a continuation chunk is not a restart point. A rescan backs up to the chunk's head, and never resyncs on a continuation chunk.
- **Rendering:** a continuation of a fence or table is rendered with the head's opening line or header rows put back in front. Render ops always get it. The Markdown slice gets it only when the chunk before isn't drawn right above.

## Results
| Case | Window before | Window after | Lectern.app |
| --- | --- | --- | --- |
| 10 MB paragraph | 20 MB | 66 KB, 0.2 ms | — |
| 10 MB unclosed fence | 20 MB | 69 KB, 0.1 ms | 25.5 MB, opens in 319 ms |
| 1M tasks (18 MB) | 86 MB, 776 ms | 153 KB, 0.9 ms | 300k tasks: 45.6 MB, opens in 300 ms, scroll p99 0.9 ms |

**Proof:** the fixed-seed suite runs with a 200-byte `CHUNK`, so random edits constantly split and merge chunks, and still matches a full rescan. The parity suite exempts continuation chunks (they're not parser boundaries by design).

**Seams:** `LecternBlockInfo.cont` tells Lectern.app which rows continue the row above. Joined code chunks draw as one box: square corners and no block padding where they meet, so a code block over 32 KB reads as one.

**Also found:** `mac/build.sh` didn't relink when only the Rust core changed, because SwiftPM doesn't track the static library. It now removes the stale binary first.
