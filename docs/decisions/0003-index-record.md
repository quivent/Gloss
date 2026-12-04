# 0003 24-byte records, 32-bit ids, no side tables

**Date:** 2026-12-04 · **Status:** accepted · **Spec:** §4.2–4.3

- **Offsets are `u32`.** Documents over 4 GiB are refused (`E_TOO_LARGE`), where the spec had planned segmented `u64` offsets. No realistic Markdown document is that large, and the segment logic costs code on every path.
- **IDs are 32 bits**, folded from the content hash and bumped on collision in document order. They are carried forward on refresh, and a block changed in place keeps its ID. This replaces the heading-path scheme, which changed every ID under a heading whose text was edited.
- **Change marks** are a flag bit, so the seen store costs no memory beyond the index (B15).
- **Task counts** above 15 are recomputed from the block's bytes when needed, instead of being kept in a side table.
