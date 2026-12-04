# Purpose

## Mission

Make reading a Markdown document cost about as much as the part of it on screen, and make a document that an agent is still writing as easy to follow as a chat reply.

## The problem

1. **Memory grows with the document, not with the view.** Typical readers and editors hold the raw text, a parsed tree and a fully rendered copy (an `AttributedString`, a DOM in a WebView) all at once. Even Typora, the reference for this project, renders the document as a DOM in WKWebView. Its memory and its largest comfortable file are what Lectern is measured against ([METHODS.md §4](METHODS.md#4-measurement)). How it behaves on large files is to be measured, not assumed.
2. **Live files are reloaded, not updated.** When an agent appends a section, most viewers reparse and re-lay-out everything, lose the scroll position, and flicker. Viewers that do not watch the file never show the change at all.
3. **Agent output lands in the wrong place.** Specs, implementation plans and reports are files, but in Claude Code the person sees them only as diffs scrolling past in the transcript. Seeing the document as a document means switching apps.
4. **Progress is buried.** A spec with forty task boxes is a progress report, but nothing reads it as one. Agents re-read the whole file (and spend tokens doing so) just to see what is left.
5. **Embedding a reader is heavy.** Apps that want to show Markdown usually pull in a WebView or a large UI toolkit component.

## Solution approach

- **Index, don't copy.** Map the file into memory and keep only a compact index of block boundaries (≈24 bytes per block). Parse inline content and lay out blocks only inside a window around the viewport, with a bounded cache.
- **Update from restart points.** A change is reparsed from the nearest safe restart point before it, and the result is a change set of block IDs. Frontends patch what changed and keep the reader's anchor.
- **Bring the document to the chat.** A Claude Code pane draws the visible window with the engine's own Markdown renderer. It redraws when an agent's Write or Edit to that file finishes, and it can follow the change.
- **Read progress structurally.** Task lists roll up per heading. Agents and people get "Section 4: 7/12" from the index without reading the text.
- **One small core, thin shells.** All parsing and indexing lives in `lectern-core`. The Mac app, the plugin, the CLI and other applications talk to it through a C ABI or a line-based JSON-RPC protocol.

## Value propositions

| For | Value |
| --- | --- |
| People reading long docs | Opens large files instantly, scrolls smoothly, uses little memory, keeps your place |
| People supervising agents | Watches a spec fill in beside the chat; ticks tasks; sees what changed since last look |
| Agents | Present a report in one tool call; read progress or an outline for a few dozen tokens instead of thousands |
| App developers | Embeds a reader through a C header or a small JSON-RPC protocol (`hello`, `open`, `window`, `subscribe`, `close` are enough) |

## Success metrics

The budgets themselves are in [SPECIFICATION.md §7](SPECIFICATION.md#7-performance-and-memory-budgets). They count as success only when the benchmark in [METHODS.md](METHODS.md#4-measurement) measures them.

1. **Memory (against Typora):** on the 10 MB corpus document, Lectern for Mac uses **≤ 1/5** of Typora's total footprint. Typora's total includes its WebKit content processes. Lectern's marginal footprint stays ≤ 1.5 MB per MB of document.
2. **Capacity (against Typora):** Lectern opens, scrolls and searches files at least **10×** larger than the largest file Typora handles within the same latency limits. Lectern also meets its own budgets up to 500 MB.
3. **Latency:** first paint of a 10 MB file ≤ 80 ms. An appended block appears in the view ≤ 50 ms after the write finishes. Scrolling holds the display's refresh rate.
4. **Liveness:** the pane reflects an agent's Write/Edit by the end of that tool call in 99% of runs, with no lost scroll anchor.
   - *Status (2026-12-04):*
     - **Agent writes:** the plugin refreshes inside the Write/Edit hook, before the result returns. That's deterministic, and a plugin test covers it.
     - **Writes from outside Claude Code:** `bench/tools/liveness.py` delivered 300 of 300 appends and atomic rewrites, p50 41 ms, p99 72 ms.
     - **Anchor:** kept across inserts above it (Mac screenshots identical; plugin follow and anchor tests).
5. **Token saving:** `lectern_progress` on a 40-task spec costs ≤ 5% of the tokens a full re-read costs.
6. **Integration cost:** a new host embeds the reader with ≤ 150 lines of glue code (measured on the reference clients).

## Design reference: Typora

Typora is the bar for how a Markdown tool should *feel*. Content comes first and the chrome stays out of sight until it is called. You read typeset text, not syntax. The outline is one keystroke away. It feels native and calm. Lectern meets that bar as a **reader** and adds what Typora does not aim at: documents that change while you read them, change marks, progress roll-ups, and a pane inside Claude Code.

Lectern does not copy Typora. Its look, themes, icons and layout are its own, and nobody reads or reuses Typora's bundled source. Typora is studied only by using it and measuring it as a black box ([METHODS.md §4](METHODS.md#4-measurement)).

## Related projects

- **Folio** (`~/enigma`, packaged as `Folio.app`) is a separate project, a native design workshop. Lectern shares no code, name, bundle ID or file types with it.
- **Markup** (`~/Markup`) is a separate project, a Markdown editor whose own target is Typora. Lectern does not replace or modify it. If Markup is ever benchmarked with Lectern's harness, its numbers are reported relative to Typora, as Lectern's are ([METHODS.md §4](METHODS.md#4-measurement)).

## Non-goals

- Editing Markdown in general. Lectern is a reader. Its only writes are task toggles and front-matter status, both version-checked ([SPECIFICATION.md §4.6](SPECIFICATION.md#46-writes)).
- Rendering raw HTML, running scripts, or loading remote content.
- A plugin ecosystem, themes marketplace, sync or cloud.
- Exact CommonMark rendering parity across every frontend. The plugin pane uses Claude Code's own renderer, by design.
