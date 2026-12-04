# 0009 Folding, links and opening at a position

**Date:** 2026-12-04 · **Status:** accepted · **Spec:** §4.9, §5.4–5.5, §6.1–6.2, §9 · **INTENT:** F5, F8, F11, F15–F17

## Context
The outside audit and Jay's "fix the obvious ones" left several reader features open:
- folding;
- `#heading`, `#b-<id>` and `file:line` links;
- copying a block from the pane;
- paging and search in the pane;
- opening Lectern.app at a position.

Each needed a choice of where the logic lives.

## Decisions
1. **Headings are addressed by GitHub-style slugs in the core** (`h:<slug>` and `#<slug>` anchors, `slug` in `outline`), not by text matching in the frontends. Duplicates take `-1`, `-2` as on GitHub, so links written for GitHub resolve here too.
2. **The pane folds through the core.** `window` takes `fold: [heading ids]` and skips those sections when it collects blocks. Paging and the byte budget therefore see only visible blocks, and the pane never cuts Markdown itself (CLAUDE.md rule 6). A fold whose section holds the anchor is dropped, and the result lists the folds applied, so any jump into a fold (search, outline, links, next change) unfolds it.
3. **The Mac app folds with `NSTableView.hideRows`,** because its rows are already blocks. Folds are kept by heading ID and re-applied after each live update, so they survive an agent's edits.
4. **Fold IDs live in the pane's `$.state` doc value**, not document text, so they survive a plugin reload. The module set is only the working copy, because a render may not write state.
5. **Links:**
   - `file_links` also rewrites in-document `#fragment` links as `file://<doc>#fragment`, so the pane can press them.
   - Fragments that look like block IDs go to that block; anything else is a heading slug.
   - `path:42` and `#L42` open VS Code at the line when it's installed, otherwise the file's default app. Lectern doesn't guess other editors.
6. **Opening at a position:** a `lectern://open?path=…&anchor=…` URL scheme. `lectern open <file> --anchor A` and the pane's `/lectern app` use it. A URL reaches a running instance without a new launch, unlike command-line arguments.
7. **Copy and quote** go through the engine (`$.ui.copy`, `$.prompt.fill`). The quote carries `doc.md#b-<id>`, so the agent can find the block again.

## How each was verified
| Feature | Mac app (in-app driver, real `NSEvent`s, background) | Pane | Core |
| --- | --- | --- | --- |
| Folding | ⌥⌘← folds (2 rows hidden), survives an append, ⌥⌘→ / ⌥⌘0 unfold; screenshot "▸ 2 blocks folded" | plugin test: `z` sends `fold`, body shows the marker, `/lectern unfold` clears | `navigation.rs`: sections skipped, anchor-in-fold drops it; fuzzed `fold` |
| `#heading`, `#b-id` | `link #phase-5`, `link #b-…`, missing heading toasts, `notes.md#second-part` opens the second window | plugin test: pressing `…plan.md#phase-1` sets `h:phase-1` | `navigation.rs`: slugs, duplicates, outline slugs |
| `file:line` | code path shared with the link handler (VS Code launcher check) | plugin test: `x.rs:42` launches the editor with `path:42` | — |
| Copy / quote | — (Copy Block exists in the context menu; not driven, to keep Jay's clipboard intact) | plugin test: `c` copies the block text, `q` fills the prompt with the quote and `#b-head` | `block` method (golden transcript) |
| `lectern://` | URL opened the second document in the running instance | plugin test: `/lectern app` passes `--anchor` | — |
| Folders | `docs/` listed 16 files, `log.md` first | n/a | — |

**Live check:** besides the plugin test kit, the installed pane was driven in a real interactive Claude Code session through a pseudo-terminal (`docs/reviews/2026-12-04-verification.md`). It showed the frame, header, document, footer keys and the Find view; Jay allowed trusting `~/Lectern` for it.
- `z` drew "blocks folded".
- `q` put `> # Live pane check` and `> (Live pane check#b-20bf8fd0)` into the prompt.
- `c` put `# Live pane check` on the clipboard ("block copied").

**Mac copy actions:** Copy Block put `# Smoke` on the clipboard; Copy Link to Block produced `…/doc.md#b-d6f96158`, and following it went back to the block. The clipboard was saved and restored around each test.
