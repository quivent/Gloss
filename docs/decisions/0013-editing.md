# 0013 Gloss edits, through one checked write

**Date:** 2026-12-04 · **Status:** accepted · **Requested by:** Jay ("Keep everything contained within Gloss, and increase the feature set without inflating resource usage or complexity, setting the floor at editing capability") · **Spec:** §4.6, §6.1, §6.2, §11

## Decision
Gloss is no longer only a reader. It edits Markdown itself, without handing off to another editor.

- **One core write, `edit`.** It does three things:
  - replaces a block (empty or whitespace-only text deletes it, with its separating blank line);
  - inserts new blocks after a block;
  - inserts new blocks at the top, after any front matter.
- **Same guarantees as `toggle_task` and `set_status`:**
  - version and fingerprint checked;
  - symbolic links refused;
  - bytes spliced, so the rest of the file, invalid UTF-8 included, is kept;
  - the file's line endings used;
  - the fingerprint re-checked just before the rename, so an agent's write that lands meanwhile is never lost;
  - the writer's own blocks marked seen.
- **Nothing new is held in memory.** The text lives in the editor until it is saved.
- **Gloss in Vision** (`web/`):
  - **Editing a block:** double-click it, or ✎ in its margin, to edit its Markdown in place. ⌘↩ saves, Esc cancels.
  - **Adding and deleting:** + adds a block below; Delete removes one.
  - **Undo:** ⌘Z undoes your last edit (the reverse edits, through the same write).
  - **Empty and new documents:** an empty document offers "Start writing". "New…" in the Open dialog creates a document (`/api/new`: Markdown names only, never over an existing file, only in a folder that exists).
  - **Conflicts:**
    - If an agent wrote elsewhere in the file, the save goes through on the new version.
    - If it changed the block being edited, the editor says so, and a second save keeps your version.
    - If it deleted the block, the editor says that.
- **Gloss.app and the pane are unchanged.** Jay asked for Swift to stay out of this work. A Mac editor was started and then reverted; it is not part of this decision. The C ABI still offers `gloss_edit` for any embedding app.

## Verified
- `core/tests/writes.rs`, 4 tests:
  - replace, insert after, insert at top, delete middle and last, and a fresh open agreeing;
  - CRLF, front matter and invalid UTF-8 kept;
  - a stale version refused, with the agent's write surviving;
  - symlinks refused.
- `core/tests/fuzz.rs` now sends `edit`, including inserts with hostile text. 120,000 requests, no internal errors.
- `cli/tests/web.rs`:
  - `/api/new` refuses an existing file, a missing folder, a non-Markdown name and a request without a session;
  - an insert through the bridge writes exactly `# Hello`;
  - a stale version is refused.
- `web/tests/run.sh` (headless Chrome, private bridge), the 7 editing checks:
  - double-click opens the source;
  - saving writes the file;
  - + adds a block;
  - delete, then ⌘Z restores it;
  - a save after an agent's write elsewhere keeps both;
  - an agent changing the same block is flagged, and saving again keeps yours;
  - New… creates a document and writes it.
