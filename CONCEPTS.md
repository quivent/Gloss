# Concepts

The vocabulary used throughout the suite. Where a term has a precise data definition, the definition lives in [SPECIFICATION.md §4](SPECIFICATION.md#4-core-data-model).

## Glossary

**Source**
: The bytes of a Markdown file as they are on disk. Lectern maps the file into memory read-only and never keeps a second copy in the heap. If mapping fails (network volumes, files that are being truncated), Lectern reads it into a buffer of the same size.

**Block**
: A top-level unit of Markdown structure: heading, paragraph, fenced or indented code, list, block quote, table, thematic break, front matter, HTML block (shown as text). A whole list or block quote is one block. Its children are found only when the block is inside the window.

**Block index**
: An array of fixed-size records, one per block: byte offset, length, kind, heading level, flags, a content hash and a stable ID. It is the only per-document structure that grows with the document. Target ≤ 24 bytes per block.

**Block ID**
: A 64-bit ID that survives edits elsewhere in the file. Derived from the block's kind, its heading path and its content hash, with an ordinal to break ties. Anchors, change marks and `path#b-<id>` links use it.

**Window**
: The range of blocks a frontend draws: the viewport plus overscan (default 1 screen above and below). Inline parsing and layout happen only for blocks in the window.

**Render cache**
: Parsed inline runs for recently windowed blocks, kept in an LRU with a byte limit (default 2 MiB). Dropping it never changes what is drawn, only how fast.

**Restart point**
: A byte offset where parsing can safely start again without context from earlier text. It is the start of a top-level block that follows a blank line and is outside any fenced code, HTML block or front matter. Incremental updates reparse from the last restart point before the first changed byte.

**Reference table**
: The document-wide table of link reference definitions (`[x]: http://…`). It is the one piece of global state in Markdown. A change that adds, removes or edits a definition re-resolves only the windowed blocks that use that label.

**Change set**
: The result of an update: the version, the IDs of removed blocks, inserted blocks with their positions, and blocks whose content changed. Frontends apply change sets. They never reload.

**Version**
: A counter for each document, incremented on each applied change set, paired with the file's `(size, mtime, inode)` fingerprint. Writes carry the version they were made against and are refused if it has moved.

**Anchor**
: The block ID and pixel or row offset at the top of the viewport. When blocks above the anchor change, the frontend keeps the anchor fixed, so the text under the reader's eyes stays put.

**Follow mode**
: When on, the anchor moves to the most recently changed block (or the tail, for appends) after each change set. Turning it off restores normal anchoring.

**Change marks**
: The set of block IDs changed since the reader last saw them. A block counts as seen once it has been fully inside the viewport for 1 second, or when the reader presses "mark all seen".

**Seen store**
: Where change marks are kept between sessions: the content hashes of seen blocks for each document, in Application Support. It holds no text, costs one bit per block in memory, and is shared by the Mac app and the pane ([SPECIFICATION.md §4.11](SPECIFICATION.md#411-seen-store)).

**Reference app**
: Typora, measured as a black box. It sets the memory, latency and capacity numbers to beat and the bar for how the reader should feel ([PURPOSE.md](PURPOSE.md#design-reference-typora)).

**Roll-up**
: For each heading, the count of done and total task items in its section and subsections. Computed from the block index plus a cheap scan of list blocks. It does not need inline parsing.

**Status line**
: Values from YAML front matter that Lectern recognises (`title`, `status`, `owner`, `updated`, `progress`), shown in the header. Other keys are ignored.

**Presentation**
: An agent's request to show a document to the person (`lectern_present`). Each one is recorded in the session's report list.

## Core principles

1. **Cost follows the view.** Anything that grows with document size must be justified per byte in the budget.
2. **Update, never reload.** Every change reaches a frontend as a change set. A full rescan is an implementation detail of the core, never a visible reload.
3. **The reader's eyes are sacred.** Anchoring beats everything except an explicit follow mode.
4. **Files are the interface.** Agents write ordinary Markdown with ordinary tools. Lectern adds no markup language of its own. Task lists and front matter carry the structure.
5. **Thin shells.** Frontends draw and handle input. They do not parse Markdown.
6. **Writes are rare, small and checked.** The core writes only to toggle a task or set front-matter status, and only when the version still matches.

## Architecture at a glance

```
                 file on disk  ◄──────── agents (Write / Edit), editors, scripts
                      │ mmap, FSEvents/kqueue
               ┌──────▼───────┐
               │  lectern-core  │  block index · windows · change sets · roll-ups · search
               └──┬────┬────┬─┘
        C ABI     │    │    │   JSON-RPC (stdio / unix socket)
        ┌─────────┘    │    └─────────────────────┐
  ┌─────▼──────┐  ┌────▼─────────┐        ┌───────▼────────┐
  │ Lectern.app  │  │ lectern CLI /  │◄──────►│ Claude Code     │
  │ (TextKit 2)│  │ daemon       │ stdio  │ plugin (pane,   │
  └────────────┘  └────▲─────────┘        │ tools, commands)│
                       │                  └────────────────┘
                  other apps (thin clients: ts / python / swift)
```

## Rendering model

The core returns a window as two things. Frontends use whichever suits them:

- **Markdown slice:** the source bytes of the windowed blocks, with link references resolved and appended. The Claude Code pane hands it to the engine's `Markdown` element. A simple host can show it in any Markdown view.
- **Render ops:** a compact list of styled runs for each block (text, emphasis, code, link, task box, table cell). Lectern for Mac turns these into `NSAttributedString` fragments for TextKit 2. Its viewport-based layout keeps only visible fragments laid out.

## Live-update model

There are two signals and one path:

1. **Tool-call signal (plugin only):** when a Write, Edit or MultiEdit call on a watched path finishes, the plugin asks the core to `refresh`. This happens before the tool's result reaches the transcript.
2. **File-system signal:** FSEvents or kqueue in the daemon, debounced 30 ms, for writes from editors, scripts and other sessions.

Both call the same `refresh`. It compares the fingerprint, finds the first changed byte (with an append fast path), reparses from the restart point, diffs block hashes and emits one change set.
