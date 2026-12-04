# 0004 The Mac reading view is a table of blocks

**Date:** 2026-12-04 · **Status:** accepted · **Spec:** §9

## Context
§9 first described one `NSTextView` over `NSTextLayoutManager` (TextKit 2), with a custom `NSTextContentManager` that pulls paragraphs from the core. TextKit 2's viewport layout virtualises text fragments. But writing a correct custom content manager, and estimating heights for tens of thousands of fragments without laying them out, is the riskiest part of the app.

## Decision
A view-based `NSTableView` where each row is one core block. Each row is a TextKit 1 `NSTextView` with the block's attributed string. Only visible rows exist, and rows are recycled. Heights are estimated from `LecternBlockInfo` and replaced by measured heights while the anchor is held.

## Consequences
- Virtualisation follows the core's own unit (the block), with cheap row-to-ID mapping (`lectern_blocks`, `lectern_find`) and simple anchoring. Inserting text above the viewport left the screen pixel-identical.
- Text selection works within one block, not across blocks. Copying several blocks needs "copy block" or a later cross-row selection.
- The first build leaked a row view for every scrolled row: 15,672 views and 523 MB on a 10 MB file. The agent fixed it by making rows reusable, and footprint then stayed at 33–46 MB through a scripted scroll.
- An uncompiled change (`LayerBox` in `BlockView.swift`: decoration drawn as layers instead of CPU path fills, which profiling showed taking about half the main thread during scrolling) is waiting for disk space to build.
