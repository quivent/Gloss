# Lectern for Mac

A native AppKit reader over `lectern-core`, linked in-process as a static library
(decision D2: no daemon, no IPC on the scroll path).

```bash
./mac/build.sh                     # core (release) → swift build -c release → mac/Lectern.app, ad-hoc signed
open mac/Lectern.app --args /path/to/file.md
open -a "$PWD/mac/Lectern.app" file.md
```

`build.sh` refuses to run below 9 GiB free. All Swift build output stays in `mac/.build`
(no Xcode, no DerivedData). The app is about 1.3 MB.

## Layout

| File | Role |
| --- | --- |
| `Package.swift` | SwiftPM package: `CLectern` (system-library module over `core/include/lectern.h`) and the `Lectern` executable, linked against `target/release/liblectern_core.a` |
| `Sources/CLectern/module.modulemap` | Clang module for the C ABI (points at the header in `core/`; nothing is copied) |
| `Sources/Lectern/Core.swift` | `CoreDoc`: thin wrapper over the C ABI (open, blocks, window, refresh, search, outline, summary, toggle_task, seen) |
| `Sources/Lectern/Renderer.swift` | Render ops → `NSAttributedString` (no Markdown parsing in Swift) |
| `Sources/Lectern/ReaderController.swift` | One document window: virtualised table, anchoring, live updates, change marks, find, follow, header |
| `Sources/Lectern/BlockView.swift` | Row view (TextKit 1 `NSTextView`), row metrics and height estimates |
| `Sources/Lectern/Attachments.swift` | Task checkbox cell, image cell, the 24 MB decoded-image LRU |
| `Sources/Lectern/OutlineSheet.swift` | ⌘⇧O outline sheet |
| `Sources/Lectern/Overlays.swift` | Header, toast, find bar, keyboard scrolling |
| `Sources/Lectern/Support.swift` | Block LRU, measurer, file watcher, debug hooks |
| `Resources/Info.plist` | `local.jay.lectern`, Markdown as *Viewer* (rank Alternate) |

## Architecture (decided)

- **Virtualised by block.** The reading view is a view-based `NSTableView` (one column, no
  header, no selection, no grid). Each row is one core block; only visible rows get views.
  A row is a non-editable, selectable TextKit 1 `NSTextView` showing an attributed string
  built from the block's render ops. Rows are recycled by the table.
  This differs from SPECIFICATION §9, which describes one `NSTextView` over an
  `NSTextLayoutManager`/`NSTextContentManager`. The table gives exact per-block
  virtualisation, cheap row heights for tens of thousands of blocks, and simple anchoring;
  the spec text needs updating by its owner (see "Spec drift" below).
- **Fetching.** Visible rows plus about one screen of overscan on each side are fetched in
  batches with `lectern_window(doc, "i:<row>", 0, n-1, 0, LECTERN_OPS)`. Attributed blocks
  are kept in an LRU of at most 512, keyed by block id.
- **Row heights.** Until a block has been laid out its height is estimated from
  `LecternBlockInfo` (`len`, `kind`, `level`). Exact heights are measured once with a shared
  TextKit 1 measurer at the column width and cached by id (4 bytes + key per block seen).
  When exact heights replace estimates, the first visible block and its offset are recorded
  before `noteHeightOfRows` and restored after, so nothing on screen moves.
- **Live updates.** A `DispatchSource` on the file (appends, in-place writes) and one on its
  folder (atomic replace) feed `lectern_refresh`, debounced 30 ms. The ChangeSet's changed,
  removed and inserted ids are dropped from the caches, block metadata is re-read
  (`lectern_blocks`), the table reloads, and the anchor (first visible block id + y offset,
  with five fallbacks below it) is restored. With follow on (⌘L) the view goes to `focus`,
  or to the end when `tail` is set.
- **Change marks.** A 3 pt accent bar left of changed blocks (`LecternBlockInfo.changed`).
  A block that stays fully visible for 1 s is reported with `lectern_seen` (batched, at most
  every 0.5 s). ⌘] / ⌘[ go to the next / previous changed block; ⌘⇧K marks all seen.
- **Tasks.** `["task", checked, item]` draws a checkbox; a click calls
  `lectern_toggle_task(id, item, !checked, lectern_version)` and applies the returned
  ChangeSet. On `E_VERSION` the view refreshes and says so.
- **Images (D3).** Local images get an attachment cell sized from the core's `width/height`
  (height reserved before decoding). Pixels are decoded off the main thread with
  `CGImageSourceCreateThumbnailAtIndex` at laid-out width × backing scale, only when a row
  draws, into an LRU capped at 24 MB. Remote images show `[image: alt · remote]` and open in
  the browser when clicked; they are never fetched.
- **Column.** View › Column Width: **Wide** (default: window minus 40 pt each side, 24 pt in
  narrow windows, up to 880 pt, centred), **Narrow** (~68 characters of 17 pt New York,
  528 pt) and **Full** (window minus padding). Persisted in UserDefaults; ⌘0 cycles. Resizing
  reflows live, keeping the anchor. Code blocks are not wrapped and tables that need more
  than ~110 pt per column are laid out wider; both scroll horizontally inside the block only.
  Tables are `NSTextTable`s, so cells wrap within the column otherwise.
- **Chrome.** Transparent title bar; the traffic lights and a one-line header
  (title · status · done/total · ● changed · following, with a 2 pt progress line) fade in
  when the pointer nears the top edge or the document changes. ⌘F find bar (core `search`,
  hits highlighted only in visible rows, Return / ⇧Return / ⌘G step). ⌘⇧O outline sheet
  (headings with roll-ups, filter field, ↑/↓, Return jumps). ⌘D toggles dark/light
  independent of the system (View › Use System Appearance resets).
- **Typography.** New York 17 pt body, line height ~1.5; SF Mono 14 pt code; headings in
  New York semibold/bold; one accent colour (change marks, checked tasks, progress).
  Warm paper / soft charcoal backgrounds. Lectern's own look; nothing taken from Typora.
- **Windows.** One window per document (keyed by real path). Default 1000 × 760 pt,
  centred; size and position are then remembered per document. Opens from Finder,
  `open -a`, command-line arguments and ⌘O.

## Debug hooks (launch tests and benches only)

`--debug-file <path>` appends lines to `<path>`: the window number, pid and column width at
open, and per change `apply_ms` with a breakdown and wall-clock time. With it set,
`SIGUSR1` writes a PNG of every window to `<path>.<n>-<i>.png` and `SIGUSR2` pages every
window down one screen. `--autoscroll` pages through the whole document on a 120 Hz timer
and logs the time. `LECTERN_SEEN_DIR` (read by the core) keeps test runs out of the real
seen store.

## Spec drift (for the spec owner)

- §9 *Window/Content* describes `NSTextView` + `NSTextLayoutManager` + a custom
  `NSTextContentManager`; the app uses the block table described above.
- §9 *Appearance* and INTENT §4 say "68-character measure"; the default is now the Wide
  column (owner's design change, 2026-12-04) with 68 characters as the Narrow choice.

## Test driver (launch tests only)

`--debug-commands <file>`: the app polls the file every 100 ms and runs each new line, logging `cmd <line> => <result>` to the `--debug-file` log. Commands:

| Command | What it does |
| --- | --- |
| `state` | One line with what tests check: version, first row, unseen, follow, header, find state, sheet, first responder, column, appearance, window number |
| `key <spec>` | A key such as `cmd+shift+o`, `esc` or `pagedown` |
| `type <text>` | Typed text |
| `click-task <n>` | A real `NSEvent` click at the n-th visible checkbox |
| `scroll-row`, `top`, `bottom` | Scroll positions |
| `front`, `back` | Order the window in front or behind without taking keyboard focus |
| `frames` | Page-jump stress scroll |
| `smooth <pt> <frames> <start>` | B11 scroll |

How input is delivered:
- **Shortcuts:** in the background there is no key window, so the driver finds the menu item bound to the shortcut and sends its action. This checks the binding as well.
- **Text fields:** typing and Return/Esc go through the field editor (`insertText`, `doCommand(by:)`), because the input system ignores synthetic key events.
- **Everything else:** sent through the window as AppKit would.

None of this needs Accessibility permission, because the events never leave the process. The log also gets an `open_ms` line per window (B6, by stage) and a `change` line per ChangeSet.
