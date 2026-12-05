# Work log

## 2026-12-04: v0.1 fabricated from the spec suite

**Built**
- **Core** (`core/`, Rust): snapshots by APFS clone, a conservative block scanner, a 24-byte block index, incremental refresh with carried IDs, windows with render ops, file links and byte offsets, outline and roll-ups, search, version-checked writes, the seen store, images by header size, and the C ABI (`core/include/gloss.h`).
- **CLI and daemon** (`cli/`): one-shot commands; `serve --stdio`; a socket daemon per binary build with file watching (FSEvents, 30 ms debounce); and the `rpc` / `subscribe` clients the plugin uses.
- **Reference clients** (`clients/`): TypeScript (92 lines), Python (98) and Swift (92), all run live.
- **Claude Code plugin** (`plugin/`), built by the Plugin role: pane, `/gloss`, model tools `present` / `progress` / `outline`, refresh on Write/Edit, follow, change marks, tasks, images at their block, and a degraded mode.
- **Mac app** (`mac/`), built by the Mac role: a table of blocks, live updates with anchoring, change marks, tasks, images, outline, find, and a wide default column like Typora's (Jay's change).
- **Bench** (`bench/`): the core budgets, the daemon (B5), and a black-box app harness with a capacity ladder. The harness refuses to touch an app that is already running.

**Verified**
- `tools/cargo test --workspace`: unit tests, parity, fixed-seed suite, golden protocol and `file_links`; all pass. `clippy -D warnings` is clean.
- Parity: 0 unsound boundaries across 959 CommonMark + GFM examples; coverage 97.3% on the examples and 99.3% on the corpus; 2 known missing headings (decision 0002).
- Fixed-seed suite: 500,000 random edits ran clean after three bugs it found were fixed.
- Stress test: 300 in-place rewrites during 150 window reads gave 0 errors, no crash, and a final index equal to a fresh scan.
- Plugin: `claude plugin validate` passes with warnings (no author; no LICENSE, which matters only for directory submission). Type-check passes. `claude plugin test`: 9 of 9 pass. In a headless `claude -p` run against the real binary, the three tools returned correct results.
- Mac: `./mac/build.sh` builds Gloss.app (1.3 MB). Launch, live append, insert-above (pixel-identical) and the wide column were checked in screenshots.

**Budgets measured**: [`docs/bench/2026-12-04-core-full.md`](bench/2026-12-04-core-full.md) and [`docs/bench/2026-12-04-core-quick.md`](bench/2026-12-04-core-quick.md)
- B1 24 B/block ✅ · B2 0.87 MB heap per 10 MB doc ✅ · B5 6.0 MB daemon footprint ✅ · B7 13.8 ms to index 10 MB ✅ · B9 7.1 ms ✅ · B12 129 tokens, 2% of a realistic spec ✅
- B8 append: 6.4 ms at 10 MB, 38.7 ms at 50 MB. The budget was revised to 1 ms per MB because the check reads every byte (decision 0005).
- Mac footprint: 22–23 MB after opening a 10 MB file, 33–46 MB during a scroll. These come from the Mac role's runs and are not yet in a bench report, so they are not budget claims.

**Open**
1. **Typora reference (B3, B14, design walkthrough) is not run.** Typora was open in Jay's session and the harness never touches a running app. When Typora is closed:
   - `tools/cargo run --release -p gloss-bench -- app /Applications/Typora.app bench/corpus/corpus-10m.md`
   - `tools/cargo run --release -p gloss-bench -- capacity /Applications/Typora.app --max 50`
   - then the same two commands for `mac/Gloss.app`
2. **Disk:** free space fell to 8.5 GiB because of activity outside Gloss. Gloss itself uses about 110 MB (`target` 38 MB, `mac/.build` 68 MB, after removing the 58 MB regenerable corpus). Builds stopped at the floor in `tools/cargo` and the 9 GiB floor in `mac/build.sh`.
3. **One uncompiled Mac change:** `LayerBox` in `mac/Sources/Gloss/BlockView.swift` (decoration drawn as layers, for scroll smoothness). Build it once there is room, and revert it if it fails.
4. **Not measured:** B6 (first paint), B10 end to end, and B11 (scroll frame times; scripted input needs Accessibility permission), plus B13.
5. **Core requests from the Mac role:**
   - pass footnote definitions with render ops (`[^1]` currently shows literally);
   - a C-ABI flag for "ops without markdown" (the RPC already has `markdown:false`).
6. **Mac, built but not exercised by input:** task clicks, the outline sheet, the find bar, seen after 1 s. Not done: dropping a folder.
7. **Plugin:** the pane scrolls within the fetched window only; the anchor doesn't move with it yet. `/gloss app` can't pass the reading position.
8. **The licence is Jay's call.** The plugin directory check wants a LICENSE; the README says all rights reserved until decided.
9. **Nothing is committed.** The repository is initialised; committing waits for Jay.
10. **A start-up hook asked agents to run `project_entry.py reserve` for this folder.** Nobody ran it; it's for Jay to decide.

## 2026-12-04 (later): measurements, feature tests, outside audit

**Measured** (`docs/bench/2026-12-04-mac.md`, decision 0006):
- B3 absolute ✅ 25 MB at 10 MB · B4 ✅ about 0.16 MB per MB · B13 ✅ 23.2 MB peak over 500 images · B10 backend ✅ p95 ≤ 17 ms.
- B11: p99 ✅ 6.4–7.3 ms flat with size; "no frame over" ❌ (0.17–0.42%).
- B6 ⚠️ median 85 ms at 10 MB, budget 80 ms.
- B14 ❌ 100 MB within 2 s, 200 MB takes 3.1 s, target 500 MB.
- Typora not run: it was open in Jay's session.

**Fixed along the way:**
- **Key view loop:** recomputing it took 11.5% of the main thread during scroll; worst frame 679 → 102 ms in the page-jump stress.
- **Focus after a task click:** keys stopped scrolling.
- **Harness, absolute paths:** `open -a` needs an absolute path.
- **Harness, WebKit attribution:** it charged other apps' WebKit processes to Gloss (158 MB reported instead of 33). It now uses the responsibility record.
- **Footnotes in ops:** `[^1]` showed literally.
- **Ops-only C ABI flag**, plus a per-version reference cache.
- **Plugin `file_links`:** double encoding, and reference definitions not rewritten.

**Outside audit (fresh reviewer, read-only).** Confirmed in code, not yet fixed:
1. A panic poisons the daemon's locks, so it stays dead. A trigger: `%` followed by a non-ASCII character in a link.
2. The pane marks blocks seen that were never on screen. Two processes overwrite each other's seen store. Deletions leave no trace. `open_path` drops a change set.
3. Writes: a race between the check and the rename; byte offsets taken from lossy text; `set_status` rewrites invalid UTF-8.

Also open: the pane can't scroll past its window or search; `#heading` and `file:line` links; doc drift (README says TextKit 2; §8 claims `getpeereid`); no fuzzing; nothing committed.

Free disk fell from 9.9 to 6.9 GiB during the day, from activity outside Gloss. Gloss uses about 120 MB.

## 2026-12-04 (evening): audit fixes (decision 0007)

All three confirmed bug groups from the outside audit are fixed and tested.

**Daemon resilience**
- Requests run under `catch_unwind`, and locks recover from poisoning.
- Link paths are decoded as bytes.
- A real `getpeereid` check on every connection.
- Socket folders fall back to `/tmp` when the path would not fit a socket address. The new daemon test found this: a long `GLOSS_SOCKET_DIR` or `$TMPDIR` made bind fail silently.

**Change marks**
- The seen store merges on write under `flock`, and the writer adopts the merged set.
- Marks sync live: a daemon `seen` notification, a `window` sync, and `gloss_sync_seen` in the Mac app.
- `removed_unseen` leaves a trace of deletions.
- `open_path` no longer swallows change sets.
- The pane marks seen only blocks fully on screen.

**Writes:** byte-exact, with verified mark bytes, CRLF kept, and a fingerprint re-check just before the rename.

**New tests**
- `core/tests/writes.rs` (6), `core/tests/seen_store.rs` (2), `core/tests/fuzz.rs` (120,000 requests clean; it found an overflow in `search`, now fixed), `cli/tests/daemon.rs` (a real daemon end to end).
- Plugin: 2 new tests, 11 in all.
- The golden transcript's byte offsets no longer depend on the temp folder's path.

**Live checks**
- Mac ⇄ daemon: a mark written by the daemon cleared in the app within 1 s; a deletion showed "1 removed"; ⌘⇧K cleared it.

**Docs:** README, METHODS, PURPOSE and spec drift corrected. INTENT's feature table now shows ✓ / ◐ / ✗ honestly.

**Gate:** `tools/check.sh` passes: 28 Rust tests, clippy, quick bench (no regression), plugin validate + 11 tests.

**Still open (feature work from the audit)**
- The pane can't scroll past its window or search.
- `#heading` and `file:line` links don't work; copy-block links can't be followed back.
- No folding; owner and updated aren't shown.
- B14 capacity (500 MB); the B6 margin.
- The Typora comparison (Jay's call).
- Nothing is committed.

## 2026-12-04 (night): Typora comparison, obvious gaps closed

**Typora 1.14.6 vs Gloss** (`docs/bench/2026-12-04-typora-vs-gloss.md`)
- Typora renders the 1 MB file in 603 MB; Gloss in 22 MB (1/27).
- From 2 MB up, Typora shows "The file is too large to render in Typora." (screenshots at 2, 5 and 10 MB). Gloss renders 100 MB.
- B3 ✅, B14 ✅: more than 50× Typora's limit. Per Jay, files over 100 MB are not a target for now.
- Typora was launched in the background and closed after each run.

**Closed the obvious gaps** (INTENT §3 updated):
- **Pane:** `j`/`k` pages through the whole document; `/` and `/gloss find` search it, with each hit's line, and pressing a hit jumps there; the tasks view covers the whole document, grouped by section.
- **Links:** `#heading` and `#b-<id>` links work in both frontends, in the same document or another one.
- **Mac:** `file:42` and `#L42` open VS Code at the line when it's installed.
- **Headers:** owner and updated are shown.
- **Core:** `tasks` and slug anchors (`h:<slug>`, `#<slug>`); search hits carry context; `file_links` covers `#fragment` links; outline gives slugs; new C calls `gloss_resolve` and `gloss_sync_seen`.
- **Tests:**
  - `core/tests/navigation.rs` (4);
  - a plugin test for paging, search and heading links. The first run found a real bug: a loop variable named `h` shadowed the JSX factory, and the search view threw;
  - Mac driver checks of heading, block, missing and cross-document links.

**Still open:** folding; a copy-block action in the pane; `file:line` in the pane; nothing committed.

## 2026-12-04 (late): open items closed (goal: nothing clearly open)

- **Folding:**
  - Mac: `hideRows`, kept by heading ID across live updates; ⌥⌘← / ⌥⌘→ / ⌥⌘0 and option-click; "▸ n blocks folded". Tested with the driver, including a fold that survives an append.
  - Pane: `z` and `/gloss unfold`.
  - Core: `window` takes `fold`, skips those sections, marks `folded: n`, and drops a fold the anchor falls inside.
  - Tests: core navigation test, fuzzed `fold`, plugin test.
- **Pane:**
  - `c` copies the top block (`$.ui.copy`), and `q` quotes it into the prompt (`$.prompt.fill`, with `doc.md#b-<id>`).
  - `file:line` / `#L42` links open VS Code at the line, else the default app; image targets aren't pressable.
  - `/gloss app` opens Gloss.app at the pane's anchor.
- **Mac:**
  - `gloss://open?path=&anchor=` URL scheme, and `gloss open <file> --anchor A`.
  - Opening a folder lists its Markdown files, newest first, with a filter (`docs/` → 16 files, `log.md` first).
- **Install:** `.claude-plugin/marketplace.json` (local marketplace `gloss-local`) and install lines in `plugin/README.md`. Jay installs it with `claude plugin marketplace add ~/Gloss` and `claude plugin install gloss@gloss-local`; I didn't change Jay's Claude Code config.
- **B6 ✅:** median 59 ms on a machine at load 16. The core opens in the background while the window is built, and the first paint renders only the visible rows.
- **B11 ✅ in full:** 0 frames over 8.3 ms at 1, 10 and 50 MB; p99 3.4–3.8 ms. The overscan is filled incrementally.
- **Test driver fix:** named keys delivered the wrong unmodified character, so arrow shortcuts never matched.

Left to Jay, deliberately: the licence (the plugin directory wants one), git commits, and installing the plugin into Claude Code.

**Pathological documents** (`docs/bench/2026-12-04-pathological.md`, decision 0008)
- Oversized blocks are now chunked in the index. Worst window: 86 MB and 776 ms before, at most 153 KB and under 1 ms after.
- Gloss.app on a 300,000-task list: 442 MB and 15 s to open before, 45.6 MB and 0.3 s after; scroll p99 0.9 ms.
- `mac/build.sh` now relinks when only the core changed.
- Joined code chunks draw as one box (`GlossBlockInfo.cont`): no seam in a code block over 32 KB.
- METHODS now describes the testing actually done: seeded fuzzing, the in-app driver, the pathological bench.

**Liveness** (PURPOSE metric 4): `bench/tools/liveness.py` sent 300 outside writes (appends and atomic rewrites). The daemon notified on all 300: p50 41 ms (30 ms of it debounce), p99 72 ms, worst 80 ms.

**Long runs on the final code:** 1.2 million fuzzed requests (`GLOSS_FUZZ_ROUNDS=30000`) with no internal error, and 500,000 random edits with 200-byte chunks (1,000 seeds × 500 steps). Every edit's incremental index equalled a full rescan.

**Re-measured under heavy load** (load 32–37; `docs/bench/2026-12-04-mac.md`)
- B6: median 101 ms (76–172 ms), against 59 ms at load 16. It needs an idle machine, as METHODS says.
- B11: p99 ≤ 4.3 ms in every run; 3 of 9 runs had one frame over 8.3 ms.
- B14: now the median of 3 launches per step; every step to 100 MB passes.

**Jay's decisions:**
- **Licence:** all rights reserved, no licence file. The plugin is not for directory submission for now.
- **Plugin:** installed for Jay's user from the local marketplace (`gloss@gloss-local`, read from `~/Gloss/plugin`, enabled). A headless call to the installed `progress` tool returned the right result.
- **Commit:** the current state is committed.

## 2026-12-04 (close): verification and follow-ups after commit 312a10e
See `docs/reviews/2026-12-04-verification.md`.
- Mac: checkboxes take the first click in a background window (it used to be spent on bringing the window forward); the scroll measurement is clamped at the end of the document.
- Typora: a fair median-of-3 interleaved comparison at 1 MB, 779 MB vs 23.6 MB (1/33).
- B6: CPU-time measure (independent of load), median about 48 ms on the main thread.
- Live: the installed pane works in a real interactive Claude Code session (Jay allowed trusting `~/Gloss` for it).

**Tabs (Jay's request):** documents now open as native macOS tabs of one window, as in Typora (decision 0010). ⌥⌘O opens a new window. The tab bar stays visible with more than one tab, and the top inset follows the tab bar.
- Driver: 3 documents in 1 group, select, close 3 → 2 → 1.
- Screen capture: tab bar and first line clear.

**Also closed:**
- Copy Block and Copy Link to Block fired from the block's real context menu (`context` driver command).
- Typora 10/50 MB, B6 on a quiet machine and the extra live pane keys are covered by the runs that follow.

**Renamed to Gloss (Jay's request; decision 0011).** Repository moved to `~/Gloss`. The app, CLI, crates, C ABI, plugin, URL scheme and environment variables all changed name. The plugin was reinstalled as `gloss@gloss-local`, and the seen store was copied. The gate passes with no golden changes.

**Copy actions now write to a private pasteboard in tests** (`GLOSS_PASTEBOARD`, CLAUDE.md). An earlier test today wrote to and cleared Jay's real clipboard; that will not happen again. The context-menu check now uses a real right-click and keyboard selection inside AppKit's menu loop.

**Gloss for Vision (Jay's request; decision 0012).** Gloss now runs in Vision as a Contour app.
- **`gloss web`:** a loopback bridge, run as a LaunchAgent on :4563.
- **`slice`:** a new optional Contour extension for long documents.
- **`web/`:** the interface. A Files and Outline sidebar, a "new" chip, find with stepping, and a menu.
- **Vision:** catalogue entry, art, `launcher.css` rule and `APPS` entry. Vision's rebuild is left for Jay.
- **Core fix:** the outline and titles now show headings as plain text (`heading_plain`).
- **Checks:** browser checks 18/18 on a private bridge (`web/tests/run.sh`); gate green.
- **Plugin:** now has an icon.

**Editing (Jay's request; decision 0013).** Gloss now edits.
- **Core:** one new checked write, `edit`, wired into JSON-RPC and the C ABI, with write tests and fuzzing.
- **Gloss in Vision:** in-place block editing, add, delete, ⌘Z undo, "Start writing", and New… documents. A save is safe against agents writing at the same time.
- **Bridge:** `/api/new` creates documents.
- **No Swift in the Vision path (Jay):**
  - The WebKit test runner is gone from Contour; `contour-slice` was rebuilt as `fa42186`, pure JavaScript.
  - A started Gloss.app editor was reverted.
