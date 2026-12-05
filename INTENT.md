# Intent

What people and agents do with Gloss, and how each interaction should feel. The technical contract for every behaviour named here is in [SPECIFICATION.md](SPECIFICATION.md).

## 1. Users

| User | Situation | What they need |
| --- | --- | --- |
| **Supervisor** | Runs Claude Code sessions that write specs, plans and reports | See the document forming beside the chat, know what changed, tick or check progress |
| **Reader** | Opens long Markdown: logs, generated reports, books, docs | Fast open, low memory, calm typography, keeps the place |
| **Agent** | A Claude Code model or subagent producing documents | Present a file to the person, read progress or outline cheaply, know whether the person ticked something |
| **Integrator** | Builds another app that shows Markdown | A tiny API, no WebView, live update included |

## 2. Primary use cases

### UC-1 Watch a spec being written
The supervisor asks an agent for a specification. The agent calls `gloss_present` with the path, and the pane opens beside the chat. As the agent writes and edits, the pane redraws the changed blocks. In follow mode it scrolls to each change. Blocks changed since the supervisor last looked carry a gutter mark.

**Success:** the supervisor never opens another app, never loses their place unless follow mode is on, and can jump between changes with one key.

### UC-2 Track implementation against a spec
A spec contains task lists. While implementing, the agent ticks items in the file, and the pane header shows `Implementation 18/42`. Each heading in the outline shows its own roll-up. The supervisor can tick an item in the pane, and the agent sees it on its next `gloss_progress` call.

**Success:** progress is visible at a glance, and neither side needs to re-read the file to know where things stand.

### UC-3 Present a report
At the end of a task the agent writes `reports/<topic>.md` and presents it. The pane title names the report. `/gloss reports` lists every report presented in this session, newest first.

**Success:** the final report is read as a document, not as a diff in the transcript.

### UC-4 Read a very large file
The reader opens a 50 MB generated log in Markdown in Gloss for Mac. The first page appears at once, scrolling and search stay smooth, and memory stays within budget.

**Success:** no beach ball, no swap, memory ≤ 1/5 of Typora's on the same file, and files at least 10× larger than Typora's measured limit stay smooth.

### UC-5 Embed the reader
The integrator spawns `gloss serve --stdio` or links the core, and calls `open`, `window` and `subscribe`. They draw blocks with their own toolkit, or show the Markdown slice as it is.

**Success:** working live view in an afternoon, ≤ 150 lines of glue.

## 3. Feature requirements

Status in v0.1 (2026-12-04): ✓ built and tested, ◐ partly, ✗ not yet. Each mark is backed by a test or a recorded check (`docs/log.md`).

| ID | Feature | Mac | Pane | API |
| --- | --- | --- | --- | --- |
| F1 | Windowed rendering of visible blocks only | ✓ | ✓ | ✓ |
| F2 | Live update from file changes, anchor kept | ✓ | ✓ | ✓ |
| F3 | Follow mode (scroll to latest change or tail) | ✓ | ✓ | flag |
| F4 | Change marks since last view, next/previous change, removed count | ✓ | ✓ | ✓ |
| F5 | Outline with per-section task roll-up and jump; folding | ✓ (⌥⌘← / ⌥⌘→ / ⌥⌘0, option-click) | ✓ (`z`, `/gloss unfold`) | ✓ (slugs; `fold` on `window`) |
| F6 | Task toggle written back, version-checked, byte-exact | ✓ | ✓ whole-document tasks view, grouped by section | ✓ (`tasks`) |
| F7 | Search over the document | ✓ | ✓ `/` or `/gloss find`; hits with their line | ✓ (with context) |
| F8 | Relative `.md` links open in Gloss; `#heading` and `#b-<id>` links (here or in another document); `file:line` / `#L42` | ✓ | ✓ | ✓ (anchors `h:<slug>`, `#<slug>`) |
| F9 | Front-matter status line (`status`, `owner`, `updated`) | ✓ | ✓ | ✓ |
| F10 | Session report list (`/gloss reports`) | n/a | ✓ | n/a |
| F11 | Copy block / copy link to block (`path#b-<id>`), quote into the prompt | ✓ (links followed back) | ✓ `c` copies, `q` quotes into the prompt | ✓ (`block`) |
| F12 | Model tools: present, outline, progress | n/a | ✓ | n/a |
| F13 | Change marks kept across sessions, shared live by Mac and pane | ✓ | ✓ | ✓ |
| F14 | Local images inline, decoded at display size; remote images never loaded | ✓ | ✓ | ✓ |
| F15 | Pane pages through the whole document | n/a | ✓ `j` / `k` page down / up | n/a |
| F16 | Open at a position from outside (`gloss://`, `gloss open --anchor`, `/gloss app`) | ✓ | ✓ | ✓ |
| F17 | Open a folder: its Markdown files, newest first | ✓ | n/a | n/a |
| F18 | Several documents as tabs of one window, like Typora (⌥⌘O for a new window) | ✓ | n/a | n/a |
| F20 | Edit Markdown in Gloss: blocks in place, add, delete, undo, new documents; safe against agents writing at the same time (decision 0013) | ✓ (Vision) | n/a | n/a |
| F19 | Gloss in the Vision browser: a Contour app with a files and outline sidebar, live updates and the same seen marks (decision 0012) | ✓ (Vision) | n/a | n/a |

## 4. Interaction flows

### Pane (Claude Code)
1. `/gloss SPEC.md`, or the agent calls `gloss_present`. The pane opens docked at 110+ columns, or inline above the prompt when narrower.
2. The header shows `SPEC.md · in-progress · 18/42 · ● 3 changed`.
3. The body shows the window of blocks that fits `bodyRows`. Arrow keys scroll while the pane is focused.
4. Buttons on the bottom row: `[j]`/`[k]` page, `[/]` find, `[z]` fold, `[c]` copy block, `[q]` quote into the prompt, `[f]` follow, `[n]`/`[p]` next/previous change, `[o]` outline, `[t]` tasks, `[r]` reports, `[s]` mark seen (see `plugin/README.md`).
5. The outline view lists headings with roll-ups. Pressing one moves the window there.
6. The tasks view shows the visible section's tasks as buttons. Pressing one toggles the task in the file, and the pane redraws from the update event.
7. On the desktop app's minimized `widget` placement, only the title and progress bar are drawn.
8. If an agent presents a report while the terminal is too narrow for an unasked pane, the pane waits. A toast says `Report ready: <title> · /gloss to view`. Opening it yourself seats it at any width. `/gloss app` opens the document in Gloss.app.

### Gloss for Mac
- Documents open as tabs of one window, like Typora; ⌥⌘O opens a separate window.
- One window, one wide column (Jay, 2026-12-04: "wider by default, like Typora"). The text fills the window, with generous side padding, up to about 880 pt, and is centred beyond that. The default window is about 1000 × 760 pt. View › Column Width offers Wide (the default), Narrow (about 68 characters) and Full; ⌘0 cycles through them. The toolbar is hidden until the pointer reaches the top edge.
- `⌘O` opens, `⌘F` searches, `⌘L` follows, `⌘]` / `⌘[` go to the next or previous change, `⌘⇧O` shows the outline as a sheet, `⌥⌘←` / `⌥⌘→` / `⌥⌘0` fold, unfold and unfold all (or option-click a heading), `⌘⇧K` marks all seen, `⌘0` cycles the column width, and `⌘D` toggles dark mode independently of the system.
- Opening or dropping a folder lists its `.md` files, most recently changed first, with a filter.
- `gloss open <file> --anchor <b-id|h:slug>` (or `/gloss app` in the pane) opens Gloss.app at that place.

### Agent
```
gloss_present({ path: "docs/plan.md", title: "Migration plan" })
  → { opened: true, blocks: 214, progress: { done: 0, total: 31 } }
… writes / edits …
gloss_progress({ path: "docs/plan.md" })
  → { done: 12, total: 31, sections: [{ heading: "Phase 2", done: 4, total: 9 }, …] }
```

## 5. User experience objectives

- **Quiet by default.** No chrome until it is needed. One accent colour, used only for change marks and progress.
- **Never jump the reader.** Without follow mode, a change above the viewport must not move the text the reader is looking at.
- **Honest liveness.** A stale view says so. If the file disappears, the pane keeps the last window and marks it `deleted`.
- **Keyboard first.** Everything in the pane has a key. Everything in the Mac app has a menu item and a shortcut.

## 6. Quality standards

- Budgets in [SPECIFICATION.md §7](SPECIFICATION.md#7-performance-and-memory-budgets) are enforced in CI.
- A fixed-seed suite checks that incremental update matches a full rescan over thousands of random edits ([METHODS.md §3](METHODS.md#3-testing)).
- Fuzzed parser entry points; no panics across the C ABI.
- No network access in any component. Writes happen only through the version-checked path.
