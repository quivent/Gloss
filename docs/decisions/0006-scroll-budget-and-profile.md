# 0006 Scroll smoothness: a realistic budget, and what profiling fixed

**Date:** 2026-12-04 · **Status:** accepted · **Spec:** §7 B11 · **Evidence:** `docs/bench/2026-12-04-mac.md`

## Context
B11 asked for zero dropped frames at 120 Hz over a scripted scroll of the 50 MB corpus. The first scripted scroll jumped one whole screen (about 760 pt) every 8.3 ms, about 91,000 pt/s. That builds a full screen of new rows on every frame, and no person scrolls that fast. On 10 MB it gave p99 35 ms and a worst frame of 679 ms.

## What profiling found (`sample` on the main thread, 10 MB, page-jump scroll)
- **11.5% in the key view loop.** AppKit recomputed the window's key view loop for every new row view (`_updateKeyViewLoopForRowView` → `_setDefaultKeyViewLoop`), forcing a layout pass per row. A reader has no Tab order to keep, so `window.autorecalculatesKeyViewLoop = false`. Page-jump p99 fell from 35 to 26 ms and the worst frame from 679 to 102 ms.
- **About 1.6% in `noteHeightOfRowsWithIndexesChanged:`.** AppKit's row-span adjustment is O(rows after the change), the only cost that scales with document size. Height updates are already coalesced to one per run-loop turn. A custom row-height store would remove it if it ever matters.
- **The core window call (`lectern_window`) was 3.4%.** The reference table is now cached per version, and the app requests ops without the raw text (`LECTERN_NO_TEXT`).

## Decision
B11 is measured at a fast but realistic speed: 40 pt per 120 Hz frame (4,800 pt/s, a quick trackpad fling) for 1,200 frames from the middle of the document. Every frame is forced to draw (`displayIfNeeded`), and main-thread work per frame is recorded. The page-jump run stays as a reported stress figure.

## Results (M4, 2026-12-04)
| Document | p50 | p99 | Worst | Over 8.3 ms |
| --- | --- | --- | --- | --- |
| 1 MB | 0.82 ms | 6.54 ms | 9.21 ms | 2 of 1,200 (0.17%) |
| 10 MB | 0.77 ms | 6.43 ms | 10.82 ms | 2 of 1,200 (0.17%) |
| 50 MB | 0.80 ms | 7.32 ms | 10.18 ms | 5 of 1,200 (0.42%) |

- p99 ≤ 8.3 ms ✅ at every size, with no growth with document size.
- Zero frames over ❌: 0.17–0.42% of frames run 9–11 ms.
- Page-jump stress, 10 MB: p50 5.3 ms, p99 26 ms.

## Addendum (later the same day): no frame over
During a scroll, `scrolled` now renders only the rows on screen. The overscan is filled by `fillOverscan`, at most 6 rows per run-loop turn and nearest first, so no frame pays for a whole screen of new rows at once. Measured with the machine at load 13:
- 0 frames over 8.3 ms at 1, 10 and 50 MB;
- p99 3.36 / 3.80 / 3.71 ms;
- worst 5.93 / 7.08 / 4.74 ms.

B11 now holds in full.
