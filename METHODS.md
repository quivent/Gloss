# Methods

How Lectern is built, tested, measured and shipped. The contract being implemented is [SPECIFICATION.md](SPECIFICATION.md).

## 1. Development approach

**Core first, budgets first.** Build order:

| Milestone | Delivers | Exit criteria |
| --- | --- | --- |
| M0 Bench harness | Corpus generator, black-box harness for any app bundle, Typora reference runs | Typora's footprint, latency and capacity recorded in `docs/bench/typora-<version>.md` |
| M1 Core index | mmap source, block scanner, block index, outline, roll-ups, search | Block boundaries match pulldown-cmark on the CommonMark + GFM spec corpus; index ≤ 24 B/block |
| M2 Incremental | Restart points, append fast path, change sets, stable IDs | Fixed-seed suite passes (incremental ≡ full rescan) |
| M3 CLI + protocol | `lectern` CLI, `serve --stdio/--socket`, JSON-RPC v1, file watching | Protocol conformance tests; TS and Python clients each ≤ 150 lines |
| M4 Plugin | Claude Code pane, commands, model tools | `claude plugin validate` and `claude plugin test` pass; liveness test (UC-1) |
| M5 Mac app | AppKit reader, a table of blocks (decision 0004) | Memory, latency and capacity budgets met against the M0 Typora reference, by the same harness |
| M6 Hardening | Fuzzing, writes, large-file and pathological corpora | Seeded fuzzing (millions of requests) with no internal error; pathological documents bounded (decision 0008); all budgets green |

Each milestone ends with a short entry in `docs/decisions/` recording what changed and why.

**One parser.** Inline and block semantics come from `pulldown-cmark` (CommonMark + GFM tables, task lists, strikethrough, footnotes). Lectern adds the block scanner (fast top-level boundaries), the index, restart points and windowing around it. Lectern does not fork the grammar.

## 2. Implementation strategies

### Core (Rust)
- `#![forbid(unsafe_code)]` everywhere except `core/src/mmap.rs` and `core/src/ffi.rs`, which carry `// SAFETY:` notes.
- Index records are `#[repr(C)]` plain structs in one `Vec`. No per-block heap allocation.
- `u32` offsets inside a segment plus a segment base, so files over 4 GiB still work.
- Hashing is `xxh3_64` over block bytes. Change detection compares hash sequences with a prefix/suffix match, then a bounded diff of the middle.
- Errors are a closed `enum LecternError`. The C ABI maps them to codes and never unwinds across the boundary (`catch_unwind` at every exported function).

### Daemon and CLI
- One process can serve many documents. Each document is reference-counted by its subscribers and closed 30 s after the last one leaves.
- File watching: FSEvents on macOS, `notify` crate elsewhere, debounced 30 ms. A rename-over (atomic save) counts as a change, not a delete.

### Plugin (TypeScript, Claude Code hooks module)
- Kept thin: it parses nothing. It spawns `lectern serve --stdio` through `$.process.spawn` and talks JSON-RPC.
- Plugin state (`$.state`) holds only the open path, version, anchor, follow flag, change-mark count and the report list. It never holds document text. The window text is fetched for each draw.
- Without the `lectern` binary, the plugin falls back to a degraded window. It reads byte ranges with `$.fs.read({ offset, length })` from the anchor and draws them, with no outline, roll-ups or change marks, and says so in the header.

### Mac app (Swift)
- *Superseded by decision 0004 (a table of blocks, TextKit 1 rows); kept for the record:* AppKit with `NSTextLayoutManager` (TextKit 2). Its viewport layout lays out only the visible text fragments. The text content storage is backed by a custom `NSTextContentManager` that pulls paragraphs from the core window by block ID, instead of holding an `NSTextStorage` of the whole document.
- No view that lays out the whole document (a SwiftUI `Text` of the whole file, a WebView DOM). Only the viewport is laid out.
- Images are decoded only for windowed blocks, at display size (ImageIO thumbnails), in a bounded cache (SPECIFICATION §4.10).
- Typography: New York for body text, SF Mono for code, 17 pt body text, 1.5 line height. The column is wide by default, filling the window up to about 880 pt, with Narrow (about 68 characters) and Full as options (SPECIFICATION §9).

## 3. Testing

| Layer | Method |
| --- | --- |
| Block scanner | CommonMark + GFM spec examples: block boundaries and kinds must match pulldown-cmark's top-level events |
| Incremental | Fixed-seed random edits (insert, delete, replace, append, truncate) on corpus files: change set applied to old index ≡ full rescan of new file; 10k cases per CI run, 1M nightly |
| Stable IDs | Edits outside a block never change its ID; property test |
| Anchoring | Simulated viewport; edits above the anchor never move the anchored block's screen position |
| Protocol | Golden JSON transcripts in `core/tests/protocol/`; every method, every error |
| Writes | Toggle against moved version is refused; toggle survives concurrent append; atomic rename keeps inode semantics documented |
| Fuzzing | Seeded, in the normal test runner (`core/tests/fuzz.rs`): hostile documents and random, wrongly typed parameters for every protocol method; any `E_INTERNAL` (a caught panic) fails. CI runs 300 rounds (12,000 requests); `LECTERN_FUZZ_ROUNDS=30000` runs 1.2 million. The scanner and refresh are also fuzzed by the fixed-seed edit suite. `cargo fuzz` needs a nightly toolchain and isn't used. |
| Plugin | `claude plugin validate plugin/`; `tsc -p plugin/`; `claude plugin test plugin/` with seeded state from earlier `shape` versions |
| Mac app | The in-app test driver (`--debug-commands`, `mac/README.md`) sends real `NSEvent` clicks and keys inside the process and reports state. It covers tasks, outline, find, follow, change marks, seen, folding, links, columns and appearance. Frame times for B11 come from `smooth`; B6 from `open_ms`. Runs in the background without taking focus. |

## 4. Measurement

Budgets in [SPECIFICATION.md §7](SPECIFICATION.md#7-performance-and-memory-budgets) are checked by `bench/`:

- **Corpus:** `lectern-bench gen` produces deterministic documents of 100 KB, 1 MB, 10 MB and 50 MB. It mixes prose, deep lists, tables, code fences and task lists. `lectern-bench pathological` measures documents that break naive readers: one 10 MB paragraph, 100k headings, 50k link references, an unclosed 10 MB fence, a deeply nested list, and 1 million tasks.
- **Memory:** physical footprint from `footprint <pid>` (macOS), sampled after open, after a full scroll, and after 1,000 appends. RSS is recorded alongside. Each number is the median of 5 runs on an idle machine.
- **Latency:** open to first paint (signpost intervals in the Mac app, `--trace` timings in the CLI), append to on-screen, and pane redraw time from the plugin's own timing.
- **Reference: Typora.** The installed Typora (1.14.6 on 2026-12-04) is measured on the same corpus before any Lectern number is claimed. Each report records Typora's version, and a new Typora version means new reference runs.
- **Same harness, black box, for every app.** Lectern is measured the same way as Typora: launched with `open -a <app> <file>` and observed from outside. Internal signposts are extra detail and are never used in a comparison. The harness takes any app bundle, so other projects (Markup, for one) can use it to measure themselves against Typora. Running it on them is their own project's decision, and it never modifies them.
- **Counting a WebKit app's memory.** Typora draws in WKWebView, so its rendering runs in separate `com.apple.WebKit.*` processes, and the footprint of the app's own process alone undercounts it. The harness adds the processes macOS holds the app *responsible for*, read with `responsibility_get_pid_responsible_for_pid` (`bench/tools/responsible.swift`, no root needed). The first version attributed WebKit processes that merely appeared during the launch; on a busy machine that charged other apps' WebKit processes to Lectern (158 MB instead of 33 MB at 50 MB), so it was replaced.
- **Capacity.** For each app, the harness finds the largest corpus file (stepping 1, 2, 5, 10, 20, 50, 100, 200, 500 MB) it opens to a stable first screen within 2 s, scrolls end to end without a stall longer than 250 ms, and finds a word near the end of within 1 s. Each failure is logged as a timeout, hang, crash or refusal dialog.
- **Design walkthrough.** Each release includes a side-by-side walkthrough of the same documents in Typora and Lectern: open, read, outline, search, dark mode. It is scored against the design reference in [PURPOSE.md](PURPOSE.md#design-reference-typora). It covers how each feels, not how it looks. Lectern keeps its own look.
- **Black box only.** Typora's licence forbids decompiling and deriving from its source. Never open, read or copy its bundled scripts, styles or themes.
- **Reports:** `docs/bench/<date>.md` with machine, OS, commit and raw numbers. Claims in any document must cite a report.

## 5. Quality assurance protocol

1. Before a merge: `cargo test`, `cargo clippy -D warnings`, the plugin validate, type-check and test steps, and `bench --quick` (1 MB and 10 MB only).
2. Nightly: full fixed-seed suite, fuzzing for 1 h per target, full bench. If a budget regresses by more than 5%, the run fails.
3. Each release: full bench report committed, protocol changelog updated, and the plugin version bumped when its `$.state` shape changed.

## 6. Deployment and operations

- **CLI/daemon:** `tools/cargo build --release -p lectern-cli`, which produces `target/release/lectern` (1.5 MB). The plugin finds it through `$LECTERN_BIN`, then `PATH`, then `~/Lectern/target/release/lectern`.
- **Mac app:** `mac/build.sh` builds the app bundle, registers it for `net.daringfireball.markdown`, and signs it ad hoc. Distribution beyond this machine is out of scope until the owner decides.
- **Plugin:** developed with `claude --plugin-dir ./plugin`. It is installed from a local marketplace folder (`claude plugin marketplace add ~/Lectern`, then `claude plugin install lectern`), so `/reload-plugins` picks up edits. Sharing it beyond this machine is the owner's decision.
- **Versioning:** SemVer per component. The protocol carries `"protocol": 1`, and any breaking change raises it. The daemon serves protocol N and N-1.
- **Local only:** no telemetry, no network, no hosted pages. Everything stays on this machine.
