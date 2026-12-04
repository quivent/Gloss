# 0002 A conservative block scanner, held to soundness

**Date:** 2026-12-04 · **Status:** accepted · **Spec:** §4.4

## Context
Indexing must be a fast linear pass, and running pulldown-cmark over the whole document would parse every inline as well. Exact parity with pulldown-cmark on every adversarial CommonMark example would need a second full CommonMark block parser.

## Decision
`scan.rs` finds top-level blocks on its own and merges whenever it is unsure. Rendering still uses pulldown-cmark, one block at a time. The parity suite enforces the property that matters for correct windows: **every boundary Lectern emits is a pulldown-cmark top-level boundary.**
- Blocks that start with link reference definitions produce no parser events. They are exempt from the check, and they are still valid restart points.
- Front matter is accepted only at offset 0, with YAML-shaped lines, closing within 64 KiB. pulldown-cmark's metadata option is off.

## Results (2026-12-04)
- 959 CommonMark + GFM + pulldown regression examples: 0 unsound boundaries, 97.3% coverage.
- Generated corpus: 0 unsound boundaries, 99.3% coverage, no missing headings.
- 2 known missing headings, both pathological. `regression_test_140` is a setext heading inside a reference title that runs over several lines. `regression_test_198` is a task marker followed by an escaped line. The test fails if this count grows.

## Bugs the fixed-seed suite found, all fixed
- Front matter changes meaning when lines far below it change. A rescan now starts from the top when the file opens with `---` and the change is within 64 KiB.
- A resync assumed equal start offsets meant equal blocks. It now checks length, hash, kind, level and flags.
- An edit in the blank lines before the first block made the scan start mid-line. A rescan from block 0 now starts at byte 0.

After these fixes, 500,000 random edits (1,000 seeds × 500 steps) ran clean.
