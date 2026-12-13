# Specification

The technical contract for Gloss v1. Terms are defined in [CONCEPTS.md](CONCEPTS.md). Rationale is in [PURPOSE.md](PURPOSE.md). Build and test procedures are in [METHODS.md](METHODS.md).

**Status:** v0.3 · 2026-12-04 · protocol version 1 · implemented: core, CLI, daemon, clients, bench (see docs/log.md)

---

## 1. Scope

In scope for v1:
- `gloss-core`, a Rust library with a C ABI
- `gloss`, a CLI and daemon (JSON-RPC over a Unix socket and stdio)
- Gloss for Mac (macOS 14+)
- The `gloss` Claude Code plugin (Claude Code ≥ 2.1.336; terminal, desktop, VS Code surfaces)
- Thin clients: TypeScript, Python, Swift

Out of scope: general editing, raw HTML rendering, remote content, Windows/Linux GUI (the core and CLI should build there but are not tested), WASM.

## 2. System architecture

```
gloss-core (lib)          one per process; owns documents, indexes, watchers
  ├─ ffi.rs     C ABI ───────────────► Gloss.app (Swift, links libgloss_core.a)
  └─ rpc.rs     JSON-RPC 2.0 ─┬─ stdio ──► embedding hosts (gloss serve --stdio)
                              └─ socket ─► gloss daemon  $TMPDIR/gloss-$UID/gloss-<build>.sock
                                              ▲   ▲
                         gloss rpc (one-shot) ┘   └ gloss subscribe (stream)
                                              ▲   ▲
                                  Claude Code plugin (hooks module)
```

**The daemon is started on demand.** `gloss rpc` and `gloss subscribe` start it if the socket is absent, then retry for up to 1.5 s. It exits after 10 minutes with no open documents and no subscribers. The socket and its lock are named after the binary's identity (version, size and mtime): `gloss-<build>.sock`. A rebuilt or upgraded `gloss` therefore never talks to a daemon running an older binary, and the old daemon exits when idle. Only one daemon runs per build, enforced by an `flock` on `gloss-<build>.lock`. The socket directory is mode `0700`. A client that opens documents but never attaches a stream has them released after 10 minutes idle.

**Why the plugin uses two commands.** In a Claude Code plugin module, `$.process.spawn` writes stdin once and closes it, so a two-way stdio session cannot be held open. The plugin sends each request as a one-shot `$.process.run(['gloss','rpc', …])`. It holds one long-lived `$.process.spawn(['gloss','subscribe','--client',<session id>])`, whose stdout carries notifications.

## 3. Components

| Component | Language | Artifact | Depends on |
| --- | --- | --- | --- |
| `core/` | Rust 2021 | `libgloss_core.{a,dylib}`, `gloss.h` (cbindgen) | pulldown-cmark, xxhash-rust, memmap2, memchr, notify |
| `cli/` | Rust | `gloss` binary | core, serde_json |
| `mac/` | Swift 6 | `Gloss.app` | core (static), AppKit (block table, TextKit 1 rows) |
| `plugin/` | TypeScript (hooks module) | plugin folder | `gloss` on PATH (degraded without) |
| `clients/ts` | TypeScript | npm-free single file | Node ≥ 20 `net` |
| `clients/python` | Python 3.11 | single module | stdlib only |
| `clients/swift` | Swift | SwiftPM package `GlossClient` | Foundation |

## 4. Core data model

### 4.1 Source
- Each version of the file is read as an immutable **snapshot** (decision 0001). On APFS the file is cloned with `clonefile` (O(1), copy-on-write) into `~/Library/Caches/Gloss/snap/`. The clone is memory-mapped and unlinked at once, and gets `madvise(SEQUENTIAL, WILLNEED)`. A writer that truncates or rewrites the original can never pull pages out from under a reader (no SIGBUS), and the pages are clean and file-backed: the kernel can drop them, and they don't count as the process's dirty memory.
- Files under 64 KiB, files on another volume, and any case where cloning fails are read into a `Vec<u8>` instead.
- A snapshot is consistent: the file is stat-ed before and after the copy, and the copy is retried if the two differ.
- Invalid UTF-8 is replaced only in rendered output, never in the index.
- The fingerprint is `(dev, ino, size, mtime_ns)`.
- Documents over 4 GiB are refused with `E_TOO_LARGE` (block offsets are `u32`).

### 4.2 Block index record

```rust
#[repr(C)]
pub struct Block {          // 24 bytes, asserted at compile time
    pub offset: u32,
    pub len: u32,
    pub hash: u64,          // xxh3_64 of the block bytes
    pub id: u32,            // stable id (§4.3)
    pub kind: u8,           // Kind
    pub level: u8,          // heading level 1..6, 0 otherwise
    pub flags: u8,          // HAS_TASKS | HAS_REFS | RESTART | HAS_LINKS | TASKS_OVERFLOW | SETEXT | SEEN | CONT
    pub tasks: u8,          // done (high nibble) | total (low nibble)
}

#[repr(u8)]
pub enum Kind { FrontMatter, Heading, Paragraph, Fence, IndentedCode, List,
                Quote, Table, Break, Html, RefDef, Footnote }
```

**Oversized blocks are chunked** (decision 0008). A block over 32 KB (a list over 8 KB) is split into chunks: lists at top-level items, other kinds at lines, a giant line at whitespace. Every chunk after the first carries `CONT`, and a fence or table continuation renders with its opener or header put back in front. No window, render or row ever takes a multi-megabyte block whole.

There are no side tables:
- When a block has more than 15 tasks (`TASKS_OVERFLOW`), its counts are recomputed from its bytes on demand.
- The change mark lives in the `SEEN` flag bit.
- Reference definitions are found on demand from the blocks flagged `HAS_REFS`.

### 4.3 Stable block IDs
- `id = fold32(hash)`. A duplicate within the document is bumped by +1, in document order. IDs are written `b-xxxxxxxx`.
- On refresh, IDs are carried forward. A block whose bytes are unchanged keeps its ID, wherever it moves. A block whose bytes changed in place keeps its ID and is reported in `changed`. Only blocks that are genuinely new get new IDs (`inserted`), and they are guaranteed unique.

### 4.4 Block scanning and refresh
**Scanner.** One linear pass finds top-level CommonMark + GFM block boundaries without inline parsing (`scan.rs`). It is **conservative**: where it is unsure whether two constructs are separate, it merges them. A merged block still renders correctly because it is parsed as a unit; a wrong split would not. Every block start the scanner emits is a restart point: scanning from it gives the same blocks as scanning from the top. Two rules apply:
- **Front matter** is recognised only at offset 0, only when every line between the delimiters is YAML-shaped (`key: value`, a list item, an indented or comment line), and only when it closes within 64 KiB. pulldown-cmark's metadata option stays off, because it would also swallow any `---` … `---` pair later in a document.
- **Leading link reference definitions** are split off a paragraph, so a setext heading that follows them is still indexed. Definitions whose label or title spans several lines are kept whole.

The parity suite (`core/tests/parity.rs`) holds the scanner to two rules:
- Every boundary it emits is a top-level boundary for pulldown-cmark. That is 0 exceptions over the 959 CommonMark + GFM examples and the corpus.
- Every top-level heading pulldown-cmark finds is in the outline. That is 2 known exceptions, both pathological regression inputs.

Coverage of pulldown-cmark's boundaries is 97.3% on the spec examples and 99.3% on the corpus.

**Refresh.**
```
refresh(doc):
  fp' = stat(path); if fp' == fp: return None          # one stat when nothing changed
  snapshot' = load(path)                                # §4.1
  first   = first old block whose bytes (or the blank gap before it) changed   # xxh3 walk
  suffix  = longest run of old blocks, from the end, found unchanged at offset + Δsize
  rs      = first - 2   (0 when the file opens with `---` and the change is within 64 KiB)
  scan from block rs (byte 0 when rs = 0) until a fresh block starts exactly where a
      suffix block now starts AND equals it (same len, hash, kind, level, flags): resync
  match old region ↔ fresh blocks by hash (unchanged: keep id and SEEN);
      unmatched pairs in the same gap are `changed` (keep id); the rest `removed` / `inserted`
  splice; version += 1; emit ChangeSet
```
The fixed-seed suite (`core/tests/incremental.rs`) checks three things: the incremental index always equals a full rescan, IDs stay unique, and replaying the ChangeSet on the old ID list gives the new one. It ran clean on 500,000 random edits (1,000 seeds × 500 steps) on 2026-12-04, and CI runs 10,000 edits.

### 4.5 ChangeSet

```json
{ "doc": 3, "version": 42,
  "removed":  ["b-9f3a…", "b-77c1…"],
  "inserted": [{ "id": "b-a0e4…", "after": "b-55d2…" }],
  "changed":  ["b-1b88…"],
  "tail": true,
  "progress": { "done": 18, "total": 42 } }
```

`tail: true` means the change touched the last block, so follow mode scrolls to the end.

### 4.6 Writes
There are three write operations:
- `toggle_task(doc, block_id, item_index, done, expect_version)`
- `set_status(doc, key, value, expect_version)`, where `key ∈ {status, owner, updated, progress}` and the file has front matter or the call creates it
- `edit(doc, at, text, expect_version)` (decision 0013). `at` is one of:
  - a block: replace its source; text that is empty or only whitespace deletes the block and its separating blank line;
  - after a block: insert new blocks after it;
  - the top: insert new blocks after any front matter.

  The new text loses blank lines at its ends and takes the file's line endings. It is at most 4 MB.

Procedure:
1. Refuse with `E_VERSION` if `expect_version` is stale or the file's fingerprint has moved. Refuse with `E_SYMLINK` if the path is a symbolic link.
2. Re-read the file and refuse unless its bytes equal the snapshot.
3. Patch **bytes**, never re-encoded text:
   - A task mark is located with the parser's offsets on valid UTF-8, or on raw lines otherwise. It is patched only if the bytes read `[`, then ` `/`x`/`X`, then `]`.
   - A status edit splices the front-matter line and keeps the file's line endings (CRLF stays CRLF). Invalid UTF-8 elsewhere is left untouched.
4. Write a temporary file in the same folder, `fsync`, and copy the mode.
5. **Re-check the fingerprint just before the rename.** A write that landed meanwhile (an agent's Edit) is never overwritten; the call returns `E_VERSION` instead.
6. Rename over the original, then refresh. The change set is broadcast like any other, and the writer's own changed blocks are marked seen.

Known consequence: a tick replaces the file, so an agent that read the file earlier sees "modified since read" on its next Edit and has to read it again.

Tests: `core/tests/writes.rs` covers invalid UTF-8, CRLF front matter, creating front matter, a stale version with an agent's write surviving, symlinks, and file mode.

### 4.7 Roll-ups and front matter
- A task item is a GFM task list item (`- [ ]` / `- [x]` / `- [X]`) at any depth.
- A roll-up for heading `h` sums the tasks in blocks after `h` up to the next heading of level ≤ `h.level`.
- Front matter is YAML between `---` lines at the start of the file. Only scalar values of the keys `title`, `status`, `owner`, `updated` and `progress` are read. The parser accepts plain and quoted scalars only (no anchors, no tags).

### 4.8 Search
Searching scans the mapped bytes with `memchr::memmem` and returns `(block_id, byte offset in block)`, up to `limit` hits. A query of 2 characters or more is matched case-insensitively for ASCII and exactly otherwise. A search beyond the first 256 MiB returns a continuation token for the rest. Nothing is indexed.

### 4.9 Windows and render ops

`window(doc, anchor, before, after)` returns blocks around an anchor. The anchor is `top`, `tail`, `b-<id>` or `{ search hit }`. Result:

```json
{ "version": 42, "blocks": [{ "id": "b-…", "kind": "heading", "level": 2, "tasks": [1, 3] }],
  "markdown": "## Phase 2\n\n- [x] …\n",
  "refs": "[spec]: ./SPEC.md\n",
  "has_before": true, "has_after": true }
```

Further window options:
- `ops: true` gives each block its **render ops**: compact arrays mirroring pulldown-cmark's events.
  - `["s", tag, attrs?]` / `["e", tag]`, where tag is one of `p`, `h1`…`h6`, `quote`, `code {lang}`, `html`, `list {start}`, `item`, `fndef`, `table {align}`, `thead`, `tr`, `td`, `em`, `strong`, `del`, `sup`, `sub`, `link {href,title}`, `img {src,title}`
  - `["t", text]`, `["c", code]`, `["sb"]` (soft break), `["hb"]` (hard break), `["hr"]`
  - `["task", checked, item]`, `["fn", label]`, `["h", raw HTML shown as text]`
  
  Ops carry their text, because escapes and entities make it differ from the source bytes. Each block is parsed alone, together with only the reference definitions its own text uses, plus a stub for each footnote it cites, so `[^1]` becomes a `fn` op. Anything the appended definitions produce themselves is dropped.
- `front_matter: false` leaves the leading front-matter block out. Its values are in the `open` result.
- `fold: [heading ids]` skips those headings' sections: each folded heading carries `folded: n` (blocks hidden), and `folds` lists the folds applied. A fold whose section holds the anchor is not applied, so a jump into a folded section unfolds it.
- `markdown: false` (C ABI: `GLOSS_NO_TEXT`) leaves out `markdown` and `refs`. Without `ops` it also leaves out `images`, for navigation such as finding the next changed block. With `ops` it is the native scroll path: ops and images only.
- `file_links: true` rewrites relative link and image targets, and in-document `#fragment` links, in `markdown` and `refs` as absolute `file://` URLs (`file://…/doc.md#slug`), taken from the parser's own link list. Surfaces that press only absolute links (the Claude Code pane) can then follow them.
- Each block carries `at` and `end`, its UTF-8 byte offsets within `markdown`. Frontends use them to place images and marks at their block.
- The result also carries `index` (the first block's row) and `count` (the number of blocks), plus `images` (§4.10).

### 4.10 Images
- Only **local** images are loaded: relative paths are resolved against the document's folder, and absolute paths and `file:` URLs are taken as given. A remote image is never fetched. It is drawn as `[image: alt · remote]`, and pressing it opens the link in the browser.
- The core reads only the image's header (PNG, GIF, JPEG, WebP) to get its pixel size and reports it in the window's `images` list (`{block, src, alt, remote, path, width, height, format}`). Layout height is reserved before decoding, so nothing jumps.
- **Mac:** images are decoded only for windowed blocks, with `CGImageSourceCreateThumbnailAtIndex` at the laid-out width × backing scale. Decoded images are kept in an LRU limited to **24 MB** and evicted when they leave the overscan.
- **Pane:** PNG files are drawn with `Image { source: { file, format: 'png', generation: mtime } }`. The terminal reads the file itself, so no pixels pass through the plugin. Other raster formats go through `gloss thumb <path> --columns N`, which uses the system's `sips` to write a PNG at display size into `~/Library/Caches/Gloss/thumbs/` (LRU, at most 128 MB) and prints its path. An SVG of at most 131,072 characters is drawn with `Svg`, and a larger one as its alt text. Where a surface cannot draw images, the `alt` text is shown.
- An image never makes the window request larger than `max_bytes`. Images are counted separately, in budget B13.

### 4.11 Seen store
Change marks last across sessions and are shared by every frontend. If you have seen a block in Gloss.app, it is seen in the pane too.
- **Location:** `~/Library/Application Support/Gloss/seen/<xxh3(realpath)>.seen` (or `$GLOSS_SEEN_DIR`). It is never written beside the document, so it never shows up in a repository or gets committed by an agent.
- **Contents:** `LSEEN1`, the realpath, then the sorted `u64` content hashes of the blocks that were seen. It holds no document text.
- **First open:** with no seen file, everything present counts as seen. That baseline is written at once, so change marks mean "changed since you first opened it".
- **In memory:** when a document opens, the seen file is read once and each block's `SEEN` flag bit is set from it. The hash list is then dropped. Memory cost: zero bytes beyond the index.
- **Writes merge.** Each `seen` call reads the entry, takes the union with this process's seen hashes, and writes it back atomically under an `flock` on `seen/.lock`. Hashes no longer in the document are dropped once the union grows past twice the document. The writer adopts the merged set, so it also picks up the other process's marks. What the reader writes themselves (`toggle_task`, `set_status`) is marked seen.
- **Live between processes.** The daemon watches the seen folder and sends a `seen` notification (`{doc, unseen, removed_unseen}`) when another process marked something. Each `window` request also picks marks up, at the cost of one `stat`. Gloss.app calls `gloss_sync_seen` every 0.5 s. A change is detected by the entry's inode and mtime: every save renames a new file into place.
- **Removals leave a trace:** `removed_unseen` counts blocks removed since everything was last marked seen. It is carried in every ChangeSet and in `open`, shown in the headers, and cleared by "mark all seen".
- **Bounds:** at most 2,000 documents or 64 MB in total. The least recently written entries go first when a new entry is created. `gloss seen --clear [path]` removes entries.
- **Tests:** `core/tests/seen_store.rs` (two documents standing in for two processes) and `cli/tests/daemon.rs` (a real daemon receiving a mark written by another process).

## 5. Claude Code plugin

Built against the Claude Code plugin hooks API (`register(on)`, `$`). Its types come from `'claude-code'`. It is checked with `claude plugin validate`, `tsc -p plugin/` and `claude plugin test`.

### 5.1 Layout

```
plugin/
├── .claude-plugin/plugin.json
├── hooks/hooks.json               { "modules": ["./register.tsx"] }
├── hooks/register.tsx             the hooks module
├── hooks/rpc.ts                   gloss rpc / subscribe wrappers
├── hooks/view.tsx                 pane trees: document, outline, tasks, reports, widget
├── types/index.d.ts               $.state contract
└── hooks/register.test.tsx
```

`plugin.json`:
```json
{ "name": "gloss", "version": "0.1.0",
  "description": "Read and follow the Markdown documents agents write, in a pane beside the chat",
  "types": "./types/index.d.ts" }
```

### 5.2 State contract (`types/index.d.ts`)
Document text is never stored. The contract holds:

```ts
export type Doc = { path: string; doc: number; version: number; anchor: string;
                    title?: string; status?: string; progress?: [number, number];
                    changed: number; deleted?: true }
export type Report = { path: string; title: string; at: number }
declare module 'claude-code' {
  interface PluginState {
    gloss: { doc: Shaped<Doc | null>; follow: Shaped<boolean>;
             view: Shaped<'doc' | 'outline' | 'tasks' | 'reports'>;
             reports: Shaped<Report[]> }
  }
}
```

Each atom has a `shape` tag (`doc-1`, …). The tag changes whenever the stored type changes.

### 5.3 Hooks

| Event | Matcher | Does |
| --- | --- | --- |
| `session.start` | – | Registers commands and tools. Probes `gloss --version`; if it is absent, sets degraded mode. Spawns `gloss subscribe --client <session id>` in a background loop. Each stdout line is a ChangeSet that updates `doc` and redraws the pane. |
| `tool.call` | `/^(Write\|Edit\|MultiEdit)$/` (this build has no MultiEdit tool; the pattern takes it in builds that do) | `const r = await next(e)`. If `e.input.file_path` is the open document, it runs `gloss rpc refresh`, applies the change set and redraws, then returns `r`. The pane is current before the tool result reaches the transcript. |
| `ui.render` | `{ component: 'Pane', requestId: 'gloss' }` | Draws the current view (§5.4) |
| `command.run` | `{ command: 'gloss' }` | §5.5 |
| `tool.run` | `{ tool: 'mcp__gloss__present' }`, `…progress`, `…outline` | §5.6 |

### 5.4 Pane drawing
- **Opening:** `$.ui.open({ id: 'gloss', title: <file name or front-matter title> })`.
- **Header row:** `name · status · done/total · ● n changed · follow`. In degraded mode it reads `name · basic view (gloss not installed)`.
- **Body:** a `window` from the anchor, sized to `e.props.scroll` / `bodyRows`. The plugin asks for about 2× the rows in blocks and trims to fit. The `markdown` slice plus `refs` is drawn with one `Markdown` element. Its `onLinkPress` opens relative `.md` links in Gloss and passes `file:` links with a line number to the editor. The `pressableLinks` list includes only those links. The engine draws at most 100,000 characters per drawing, so the window request is capped at 60,000 bytes.
- **Footer:** `Button`s with hotkeys `j`/`k` (page down/up through the whole document: the anchor moves to the first block that did not fit), `/` (find), `z` (fold or unfold the topmost heading in view: the window is fetched with `fold`), `c` (copy the top block as Markdown through `$.ui.copy`), `q` (quote it into the prompt through `$.prompt.fill`, with `doc.md#b-<id>`), `f` (follow), `n`/`p` (next/previous change), `o` (outline), `t` (tasks: the whole document's, by section), `r` (reports), `s` (mark seen).
- **Links:** `.md` links open in the pane. `#heading` and `#b-<id>` links move the anchor, in this document or another one.
- **Outline view:** one `Button` per heading, indented by level, with its roll-up. Pressing one sets `anchor` and switches back to the document view.
- **Tasks view:** the window's tasks as `Button`s (`☐`/`☑` + text). Pressing one runs `gloss rpc toggle_task` with the current version. On `E_VERSION` it refreshes and shows a toast saying the file has changed.
- **Placement:** `widget` (desktop, minimized) draws the title and a `Progress` bar only. `inline` (a narrow terminal) caps the body at 12 rows. `dock`/`full` draw everything.
- **An unplaced pane:** a pane the person opens (a `/gloss` command or a press) is placed at any width. A pane opened by `present` is unasked, so it seats only from 144 terminal columns, or 110 once the person has opened the `gloss` pane before. Below that, `$.ui.open` resolves `{ isPlaced: false }` and the pane waits. The plugin then raises a toast, `Report ready: <title> · /gloss to view`, records the report, and sets `placed: false` in the tool result so the model can tell the person. It never launches Gloss.app unasked.

### 5.5 Slash commands
| Command | Effect |
| --- | --- |
| `/gloss <path>` | Open the path (relative to the session's working directory) in the pane |
| `/gloss follow` | Toggle follow mode |
| `/gloss outline` · `/gloss tasks` · `/gloss reports` | Switch view |
| `/gloss app` | Open the current document in Gloss.app (`gloss open --app`), at the pane's anchor |
| `/gloss seen` | Mark every block of the current document seen |
| `/gloss find <words>` | Search the document; the search view lists each hit's line, and pressing one jumps there |
| `/gloss unfold` | Unfold every folded section |
| `/gloss close` | Close the pane and unsubscribe |

### 5.6 Model tools
Each is registered with `$.tool.register` and `isDeferred: false`. The model sees them as `mcp__gloss__<name>`.

| Tool | Input | Result | Traits |
| --- | --- | --- | --- |
| `present` | `{ path, title?, anchor?, follow? }` | `{ opened, placed, blocks, progress?, changed? }` | not read-only (opens UI) |
| `progress` | `{ path }` | `{ done, total, sections: [{ heading, level, done, total }] }` | read-only, concurrency-safe |
| `outline` | `{ path, depth? = 3 }` | `{ headings: [{ id, level, text, done?, total? }] }` | read-only, concurrency-safe |

Results are returned as JSON **text**: the engine accepts only text or content blocks from a plugin tool, not objects. Found in a headless run on 2026-12-04, because the test kit does not check it.

Tool descriptions tell the model when to use them. Call `present` when a document is finished or ready for review. Call `progress` instead of re-reading a spec to see what remains. Each `present` call appends to `reports`, newest first, keeping at most 50.

### 5.7 Degraded mode
When `gloss` is not installed, the plugin uses `$.fs.read(path, { offset, length: 32768 })` from a byte anchor and trims to the last blank line. It refreshes from `tool.call` only. Outline, roll-ups, change marks and tasks are disabled. The `progress` and `outline` tools answer with `{ deny: 'gloss binary not installed' }`; `present` still opens the basic view.

## 6. Thin API

### 6.1 JSON-RPC 2.0 (protocol 1)
The transport is one JSON object per line (UTF-8, `\n`), over stdio (`gloss serve --stdio`) or the daemon socket (`$TMPDIR/gloss-$UID/gloss-<build>.sock`, mode 0600 inside a 0700 folder). Two extensions apply on the socket:
- A request may carry a top-level `"client": "<id>"`. Documents it opens are held for that client.
- `{"method":"attach","params":{"client":"<id>"}}` makes the connection that client's notification stream. When the client's last stream closes, its documents are released.

`gloss rpc [--client ID] <method> [json-params]` is the one-shot form. It prints the `result`, or exits 2 and prints the `error`. `gloss subscribe --client ID` prints the attached stream line by line.

| Method | Params | Result |
| --- | --- | --- |
| `hello` | `{ client? }` | `{ protocol: 1, version, features[] }` |
| `open` | `{ path }` | `{ doc, path, version, blocks, bytes, title?, status?, owner?, updated?, progress?, unseen, mapped }` |
| `window` | `{ doc, anchor, before?=20, after?=60, max_bytes?=60000, ops?=false, front_matter?=true, markdown?=true, file_links?=false }` | §4.9 |
| `outline` | `{ doc, depth?=6 }` | `{ headings: [{ id, level, text, done?, total? }] }` |
| `progress` | `{ doc }` | `{ done, total, sections: [{ heading, level, done, total }] }`. Only sections that hold tasks, to level 3 (B12). |
| `search` | `{ doc, query, limit?=100, cont? }` | `{ hits: [{ block, offset, context }], cont }`, where `context` is the hit's line, at most about 160 characters |
| `block` | `{ doc, block }` | `{ id, text }` (copy block) |
| `tasks` | `{ doc }` | `{ done, total, tasks: [{ block, item, done, text, heading }] }`, the whole document's tasks, at most 5,000 |
| `refresh` | `{ doc }` | `ChangeSet \| null` |
| `toggle_task` | `{ doc, block, item, done, expect_version }` | `ChangeSet` |
| `set_status` | `{ doc, key, value, expect_version }` | `ChangeSet`. `key` is one of `status`, `owner`, `updated`, `progress`. |
| `edit` | `{ doc, block \| after, text, expect_version }`: `block` replaces that block (empty text deletes it); `after` is a block id or `"top"` | `ChangeSet` (§4.6) |
| `subscribe` / `unsubscribe` | `{ doc }` | `true`. Subscribed clients get `changed` notifications. |
| `seen` | `{ doc, blocks? }` (all if absent) | `{ changed: n }` (blocks still unseen) |
| `close` | `{ doc }` | `true` |
| `stats` | `{}` | open documents with sizes, index bytes, holders |

Anchors are `top`, `tail`, `b-<id>`, `o:<byte offset>`, `i:<row>`, and `h:<slug>` or `#<slug>` for a heading by its GitHub-style slug (duplicates `-1`, `-2`; `outline` returns each heading's `slug`). `path` is also accepted in place of `doc`: the document is opened for the calling client. The daemon closes documents that only anonymous callers hold after 30 s idle, and exits after 10 minutes with nothing open and no client attached.

Every ChangeSet also carries `meta: { title?, status?, owner?, updated?, progress? }`, from the front matter and the first level-1 heading. Frontends update their header from it without re-opening the document.

Notifications: `changed` (a ChangeSet with `doc`, `meta` and `removed_unseen`), `seen { doc, unseen, removed_unseen }` (marks recorded by another process) and `deleted { doc }`.

**Robustness:** every request runs under `catch_unwind`, so a bug becomes that request's `E_INTERNAL` (-32603) error and the server keeps serving. The daemon's locks recover from poisoning. `core/tests/fuzz.rs` sends seeded random requests with hostile parameters over hostile documents (invalid UTF-8, `%` before multi-byte characters, unclosed constructs). Any `E_INTERNAL` fails the run. 120,000 requests ran clean on 2026-12-04, after the fuzzer found an overflow in `search`. A moved file shows up as `deleted`; `moved` is not sent in v1.

Errors:

| Name | Code | Meaning |
| --- | --- | --- |
| `E_NOT_FOUND` | -32001 | no such file |
| `E_VERSION` | -32002 | the document changed since `expect_version` |
| `E_SYMLINK` | -32003 | refusing to write through a symbolic link |
| `E_TOO_LARGE` | -32004 | document over 4 GiB |
| `E_NOT_UTF8_PATH` | -32005 | path is not UTF-8 |
| `E_PROTOCOL` | -32006 | bad parameters, unknown anchor or no such task |
| `E_METHOD` | -32601 | unknown method |
| `E_INTERNAL` | -32603 | a bug, caught: the request was dropped and the server keeps serving |
| `E_IO` | -32000 | input/output error |
| parse error | -32700 | the request is not valid JSON |

The golden transcript `core/tests/protocol/transcript.jsonl` pins every shape above.

### 6.2 C ABI (`core/include/gloss.h`)

```c
typedef struct GlossDoc GlossDoc;                              // opaque
typedef struct { const uint8_t *ptr; size_t len; } GlossStr;    // borrowed until the next call on the handle
typedef struct { uint32_t id, len; uint8_t kind, level, changed, tasks_done; uint32_t tasks_total; uint8_t cont, _pad[3]; } GlossBlockInfo;  // cont: continuation chunk

int      gloss_open(const char *path, GlossDoc **out);
void     gloss_close(GlossDoc *d);
int      gloss_refresh(GlossDoc *d, GlossStr *changeset_json);      // len 0 when unchanged
size_t   gloss_block_count(const GlossDoc *d);
uint64_t gloss_version(const GlossDoc *d);
size_t   gloss_blocks(const GlossDoc *d, size_t start, GlossBlockInfo *out, size_t cap);
int64_t  gloss_find(const GlossDoc *d, uint32_t id);                // row, or -1
int64_t  gloss_resolve(const GlossDoc *d, const char *anchor);      // row an anchor names, or -1
int64_t  gloss_sync_seen(GlossDoc *d);                                // unseen after picking up other processes' marks, or -1
int      gloss_window(GlossDoc *d, const char *anchor, uint32_t before, uint32_t after,
                        uint32_t max_bytes, uint32_t flags /* GLOSS_OPS | GLOSS_SKIP_FRONT_MATTER | GLOSS_NO_TEXT */,
                        GlossStr *json);
int      gloss_block_source(const GlossDoc *d, uint32_t id, GlossStr *bytes);  // zero-copy from the snapshot
int      gloss_summary(GlossDoc *d, GlossStr *json);
int      gloss_outline(GlossDoc *d, uint32_t depth, GlossStr *json);
int      gloss_progress(GlossDoc *d, GlossStr *json);
int      gloss_search(GlossDoc *d, const char *query, uint32_t limit, GlossStr *json);
int      gloss_toggle_task(GlossDoc *d, uint32_t id, uint32_t item, bool done, uint64_t expect_version, GlossStr *cs);
int      gloss_set_status(GlossDoc *d, const char *key, const char *value, uint64_t expect_version, GlossStr *cs);
int64_t  gloss_seen(GlossDoc *d, const uint32_t *ids, size_t n);   // NULL = all; returns unseen count
const char *gloss_error_message(int code);
```

Functions return 0 or a negative protocol code. A `GlossDoc` may be used by one thread at a time. Returned `GlossStr` values are borrowed and stay valid until the next call on the same `GlossDoc`. No panic crosses the ABI: every entry point catches panics and returns `-1` (`E_INTERNAL`). The library is built as `target/release/libgloss_core.a`.

### 6.3 Reference clients
Each client is one file of at most 150 lines, uses `gloss serve --stdio`, and covers `hello`, `open`, `window`, `subscribe` (callback or async iterator) and `close`. Each has a working example that prints a window and reprints it on change:

| Client | Library | Example |
| --- | --- | --- |
| TypeScript (Node ≥ 22, no dependencies) | `clients/ts/gloss.ts`, 92 lines | `example.ts` |
| Python (3.11+, stdlib only) | `clients/python/gloss.py`, 98 lines | `example.py` |
| Swift (Foundation only) | `clients/swift/GlossClient.swift`, 92 lines | `main.swift` |

All three were run live on 2026-12-04. Each printed the window, received the ChangeSet when the file was appended to, and reprinted the window.

## 7. Performance and memory budgets

These budgets are enforced by `bench/` ([METHODS.md §4](METHODS.md#4-measurement)) on an Apple Silicon Mac, median of 5 to 15 runs. MB means 10⁶ bytes. "Measured" cites the latest report under `docs/bench/`. Where it is blank, the budget is still a target. Revisions are recorded in `docs/decisions/0005-budgets.md`.

| ID | Metric | Budget | Measured (2026-12-04, M4; core: `core-full`, app: `2026-12-04-mac.md`) |
| --- | --- | --- | --- |
| B1 | Core index size | 24 B/block, no side tables | ✅ 24 B/block (asserted at compile time) |
| B2 | Core heap for one 10 MB doc (snapshot pages excluded) | ≤ 4 MB | ✅ 0.87 MB (0.09 MB per MB; 4.4 MB at 50 MB) |
| B3 | Gloss.app footprint, 10 MB doc | ≤ 1/5 of Typora's total footprint (app + the WebKit processes it is responsible for), and ≤ 60 MB absolute | ✅ Medians of 3, interleaved. At 1 MB, the size both render: Gloss 23.6 MB vs Typora 779 MB (1/33). At 10 MB: 25.1 vs 204.7 MB; at 50 MB: 31.9 vs 492.9 MB (Typora only shows "too large to render" at these sizes). `2026-12-04-typora-vs-gloss.md` |
| B4 | Gloss.app marginal footprint | ≤ 1.5 MB per MB of document | ✅ about 0.16 MB per MB (23.4 MB at 1 MB → 38.7 MB at 100 MB) |
| B5 | Daemon footprint, 20 open docs of 1 MB | ≤ 16 MB phys_footprint (RSS reported, not budgeted: it counts clean snapshot pages the kernel may drop) | ✅ 6.0 MB footprint (RSS 28 MB) |
| B6 | Open → first drawn screen, 10 MB doc (Mac app); idle machine per METHODS | ≤ 80 ms | ✅ At the quietest load available (6.4–6.9): all 10 runs within budget, median 55 ms wall, 44.7 ms main-thread CPU. At load 12–16 the median was 59–61 ms; at 33–37 it was 101 ms. The wall time approaches the CPU time as load falls (`2026-12-04-mac.md`). |
| B7 | Full index of 10 MB (snapshot + scan) | ≤ 40 ms | ✅ 13.8 ms (108 ms at 50 MB) |
| B8 | Append refresh (4 KB appended) | ≤ 1 ms per MB of document in the core (≤ 10 ms at 10 MB); ≤ 50 ms write → on screen | ✅ 6.4 ms at 10 MB, 38.7 ms at 50 MB. Revised from ≤ 2 ms: proving nothing above the append changed means hashing every byte (decision 0005). |
| B9 | Mid-file edit refresh, 10 MB doc | ≤ 10 ms core | ✅ 7.1 ms |
| B10 | Pane redraw (rpc window + draw) | ≤ 30 ms p95 | ✅ backend part p95 9.3 / 10.9 / 16.9 ms at 1 / 10 / 50 MB, including process start. The engine's drawing time can't be measured from outside. |
| B11 | Scroll (decision 0006): 40 pt per 120 Hz frame, 1,200 frames | p99 frame ≤ 8.3 ms, no frame over | ✅ p99 3.3–4.3 ms in all 12 runs at 1 / 10 / 50 MB. No frame over at load 13. At load 33–37, 3 of 9 runs had one frame over (worst 17 ms) out of 1,200. |
| B12 | `progress` result for a 40-task spec | ≤ 600 tokens, and ≤ 5% of a full read for a realistic spec | ✅ 129 tokens. 2% of a full read for a 24 KB spec; 20% for a bare 2.5 KB task list. |
| B13 | Image memory (Mac) | Decoded-image LRU ≤ 24 MB whatever the image count | ✅ peak 23.2 MB over 500 images; footprint 30.7 MB after scrolling them all |
| B14 | Capacity against Typora | Largest file rendered ≥ 10× Typora's. Files over 100 MB are not a target for now (Jay, 2026-12-04). | ✅ Typora refuses from 2 MB up (screenshots). Gloss passes every step to 100 MB on the median of 3 launches (≤ 1.9 s, at load 32): more than 50×. |
| B15 | Seen store | 0 B per block in memory (a flag bit); ≤ 8 B per seen block on disk; 64 MB total on disk | ✅ by construction (§4.11) |

All comparisons with Typora use the black-box harness on the same machine, the same corpus and the same day, with the Typora version recorded. A Typora update means the reference is run again before any comparison is claimed.

No number in a README, a report or a release note may claim more than the latest bench report shows.

## 8. Security and privacy

- The daemon listens only on its Unix socket (directory mode 0700, socket 0600, and every connection's peer checked with `getpeereid` against the daemon's own uid).
- `gloss web` (§11) is the only network socket: 127.0.0.1 only. It enforces a Host check, a per-launch `HttpOnly; SameSite=Strict` session cookie, Origin on POST, an allowlist of methods, images only from windows the client received, and a `'self'`-only CSP (decision 0012).
- Raw HTML is shown as text. Only local images are loaded (§4.10). Remote images are never fetched. Links are opened only on a press, only for `https:`, `http:` and `file:`, and always through the system or editor, never inside Gloss.
- Writes follow §4.6 only.
- The plugin registers no `tool.call` guard and denies nothing. It only observes Write/Edit results for paths it has open.
- Nothing is logged except to the debug log (plugin) or `--trace` stderr (CLI). Document content is never logged.

## 9. Gloss for Mac

Built in `mac/` (AppKit, Swift 6, SwiftPM, about 1.3 MB). The core is linked in-process as `libgloss_core.a` (D2). Architecture details are in `mac/README.md`; the reason for the block table is in decision 0004.

- **Reading view:** a view-based `NSTableView` virtualised by block. It has one column and no header, selection or grid. Each row is one core block: a non-editable, selectable TextKit 1 `NSTextView` showing an attributed string built from the block's render ops. Only visible rows have views, and rows are recycled. The window has a full-size content view with a transparent titlebar.
- **Fetching:** visible rows plus about one screen of overscan come in batches from `gloss_window(doc, "i:<row>", …, GLOSS_OPS)`. An LRU keeps at most 512 attributed blocks, keyed by block ID.
- **Row heights:** each row's height is estimated from `GlossBlockInfo` until the block is laid out. Exact heights are then cached by ID, and the first visible block and its offset are restored when estimates are replaced.
- **Anchoring:** before a ChangeSet is applied, the first visible block ID and its y-offset are recorded (with five fallbacks below it), then restored afterwards unless follow mode is on. With follow on (⌘L), the view goes to `focus`, or to the end when `tail` is set. Measured: text inserted above the viewport by an atomic rewrite left the visible text pixel-identical.
- **Live updates:** `DispatchSource` watches the file (appends, in-place writes) and its folder (atomic replaces), debounced 30 ms. Measured: applying a change took 2.5–3.4 ms, and write → applied took 34–38 ms (target ≤ 50 ms, B8).
- **Change marks:** a 3 pt accent bar in the left margin. ⌘] / ⌘[ go to the next / previous changed block, and ⌘⇧K marks all seen. A block fully visible for 1 s is reported with `gloss_seen`, batched to at most one call every 0.5 s.
- **Tasks:** `["task", checked, item]` draws a checkbox. Clicking it calls `gloss_toggle_task` with the current version. On `E_VERSION` the view refreshes and says so.
- **Outline:** ⌘⇧O opens a sheet with headings and roll-ups, a filter field and ↑/↓; Return jumps. **Search:** ⌘F opens a find bar driven by the core's `search`. Hits are highlighted in visible rows only; Return, ⇧Return and ⌘G step through them.
- **Images:** decoded at display size for drawn rows only, off the main thread, into a 24 MB LRU, with height reserved from the core's header size (§4.10). Remote images show `[image: alt · remote]` and open in the browser when clicked.
- **Design bar:** the Typora reference in [PURPOSE.md](PURPOSE.md#design-reference-typora). Typeset text, no visible syntax, chrome hidden until called (the header fades in near the top edge or on a change), outline one key away. Gloss keeps its own look (warm paper / soft charcoal, one accent colour) and takes nothing from Typora's themes or bundle.
- **Identity:** bundle ID `local.jay.gloss`, app name Gloss. It never claims Folio's (`com.quivent.enigma`) or Markup's (`local.jay.markup`) bundle IDs.
- **Appearance:** system light/dark plus a manual toggle (⌘D; View › Use System Appearance resets). Body text in New York at 17 pt with about 1.5 line height, code in SF Mono at 14 pt, one accent colour.
- **Column:** wide by default, like Typora's default proportions (Jay, 2026-12-04). The text fills the window minus about 40 pt of padding each side (about 24 pt when the window is narrow), up to about 880 pt of text width, and is centred beyond that. The default window is about 1000 × 760 pt. View › Column Width offers Wide (default), Narrow (about 68 characters) and Full; the choice is persisted, and ⌘0 cycles it. Code blocks and tables use the same width and scroll horizontally inside themselves. Only Typora's proportions are matched, by observation; nothing is taken from its bundle.
- **Document types:** registers `net.daringfireball.markdown` and `.md`, `.markdown`, `.mdown` with the role *Viewer* (rank Alternate), never *Editor*, so it does not take over as the default editor from another app. Opens with `open -a Gloss file.md` or `gloss open --app file.md`.

- **Tabs** (decision 0010): every document opens as a tab of the front reader window, with native macOS tabs as in Typora. ⌥⌘O opens a separate window. The tab bar stays visible while there is more than one tab, and the top inset follows the window chrome.
- **Folding:** a folded heading hides its section with `NSTableView.hideRows`. Folds are kept by heading ID and re-applied after every live update. Use option-click on a heading, or View › Fold Section (⌥⌘←), Unfold Section (⌥⌘→) and Unfold All (⌥⌘0). The heading shows "▸ n blocks folded". A jump into a folded section unfolds it.
- **Folders:** opening or dropping a folder lists its Markdown files (two levels deep), newest first, with a filter; Return or a double click opens one.
- **`gloss://open?path=…&anchor=…`:** a URL scheme that opens a document at an anchor (`b-<id>`, `h:<slug>`, `i:<row>`). `gloss open <file> --anchor A` and the pane's `/gloss app` use it.
- **Links:** `#heading` and `#b-<id>` links work here and across documents. `path:42` and `#L42` open VS Code at the line when it's installed, otherwise the default app.
- **Exercised on 2026-12-04** through the test driver (`--debug-commands`, synthesised events inside the process; see `mac/README.md`):
  - task clicks write the file and update progress;
  - ⌘⇧O outline, filter and Return jump;
  - ⌘F find with Return / ⌘G stepping and Esc closing;
  - ⌘L follow on append;
  - ⌘] / ⌘[ change navigation;
  - seen after 1 s while visible, and never while the window is covered;
  - change marks kept across relaunches;
  - ⌘0 column widths and ⌘D appearance.
- **Not exercised:** Copy Block (it would overwrite the clipboard), and the `E_VERSION` race on a click (covered by the core and plugin tests).
- **Bug the driver found, fixed:** after a task click, a reload recycled the focused row and focus fell back to the window, so keys stopped scrolling. Focus now returns to the table.
- **Memory and speed:** see §7 B3, B4, B6, B11, B13, B14 and `docs/bench/2026-12-04-mac.md`. Before the fix for a row-view leak, a scroll of a 10 MB file reached 523 MB.

## 11. Gloss for Vision

A Contour app in the Vision browser (decision 0012).
- **Interface (`web/`):** Contour agent runtime (pinned commit) plus `@fmvision/contour/slice`. It draws render ops with text nodes.
- **Layout:** a sidebar that shows the open document's outline as its index (current section marked; a document picked from the files tab keeps the files in view, decision 0016) and, one tab away, the folder's Markdown files (recently changed ones marked), and a bar with the folder path, an "N new" chip that jumps to the next change, find (the core's search, Return for the next match) and a menu: next change, mark all as read, copy link, Show in Finder, open in Gloss for Mac, open in editor, text size, close.
- **Bridge:** `gloss web [--port 4563]`, a client of the daemon. Endpoints: `/api/rpc`, `/api/events` (Server-Sent Events), `/api/img`, `/api/files`, `/api/recent`, `/api/open`, `/api/reveal`, `/_vision/health`.
- **Budgets V1–V8** (plan §5) are targets until measured.

## 10. Decisions (formerly open questions)

Each decision is also recorded in `docs/decisions/` when the repository gets code.

**D1. Change marks last across sessions, in a shared seen store (§4.11).**
Seeing what changed since you last looked is the main point of change marks. That matters most when you come back after an agent has worked for hours or since yesterday, which is exactly when a session-only record has been lost. The store lives in Application Support, not beside the document, so it never clutters a repository. It holds hashes, never text. In memory it costs one bit per block. Both the Mac app and the pane read it, so seen in one is seen in the other. Rejected: `$.store` in the plugin, because only the pane could see it; a sidecar beside the document, because agents would commit it.

**D2. Gloss.app embeds the core in-process and does not use the daemon.**
Scrolling fetches windows on every frame, with a budget of 8.3 ms per frame at 120 Hz (B11). An IPC round trip and JSON copies would spend that budget, and render ops point straight into the memory-mapped file only inside the same process. The app also works when no daemon is running. The cost of two indexes when the app and the pane have the same file open is ≤ 24 B per block, about 2–3 MB for a 10 MB document at worst. That is small next to B3. State that has to be shared (seen marks) goes through the seen store (D1). Each process detects changes itself from the file system. Revisit only if a bench shows both open together breaking B2 or B3.

**D3. Local images load in v1, decoded at display size in a bounded cache. Remote images never load (§4.10).**
Agent reports carry charts, and the Typora reference shows images inline, so a reader without images would fall short of both the use case and the design bar. Decoding only windowed images at display size keeps memory bounded (B13) whatever the image count. In the pane the terminal reads PNG files itself, so no pixels pass through the plugin. Remote fetches stay out for privacy and because v1 has no network access.

**D4. `present` never launches Gloss.app on its own.**
When the unasked pane cannot be placed (under 144 columns, or 110 once the person has opened it before), the plugin raises a toast, records the report and returns `placed: false` (§5.4). A pane the person opens is placed at any width, so `/gloss` always works. `/gloss app` opens the app when the person wants it. Launching an app unasked steals focus and does nothing over SSH or on a remote surface. It would also take the choice of where to read away from the person.
