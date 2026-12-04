# Verification record, 2026-12-04

## Before commit 312a10e (`/verify`, run right before the commit)
- **Tree:** the staged tree equalled the working tree (0 unstaged changes, 104 files).
- **Nothing generated staged:** no build output, corpus, app bundle, `.DS_Store` or `.env` (`target/`, `mac/.build/`, `mac/Gloss.app/`, `bench/corpus/` are ignored).
- **Secret scan** of the staged files for API keys, AWS keys, private keys, GitHub and Slack tokens: none.
- **`tools/check.sh` first run:** failed. Clippy flagged a field left unread by the capacity change (`Run.ok`). Fixed by moving it into the run JSON (`within_limit`).
- **`tools/check.sh` second run:** passed. 33 Rust tests (unit, parity, fixed-seed edits, golden protocol, writes, seen store, fuzz, navigation, daemon), `clippy -D warnings`, quick bench, `claude plugin validate` (no warnings), `claude plugin test` 14/14.
- **`./mac/build.sh`:** built `Gloss.app` (1.4 MB).

## After the commit (follow-up, committed separately)
- **Smoke test of the committed Mac build** (in-app driver, background): open, `#phase-3` link, fold / unfold all, and a 240-frame scroll (worst frame 2.5 ms) all worked.
  - **A task click in a background window didn't tick the task:** AppKit spends the first click on bringing an inactive window forward. Fixed: checkboxes accept the first click (`acceptsFirstMouse`). Retested: 0/5 → 1/5 → 0/5, file restored.
  - **The scroll measurement could run past the end of a short document:** it is now clamped like user scrolling (`constrainBoundsRect`). B11 runs started mid-document in long files and weren't affected.
- **Typora fairness:** three interleaved launches per app on the 1 MB corpus, same load (14–16). The other session's `Gloss.app` was left alone by measuring an identical copy of the bundle (`cmp` identical binary).
  - Typora 779 MB (775.8 / 779.2 / 811.3) vs Gloss 23.6 MB (22.9 / 23.6 / 26.5): 1/33.
- **B6 independent of load:** main-thread CPU time from the open request to the first drawn screen is 44–58 ms (median about 48 ms), plus about 10 ms on the core's background thread. On an idle machine that is the expected wall time. Wall time at load 12 was 50–83 ms (median 61 ms).
- **Live pane test** in a real interactive Claude Code session (pseudo-terminal 160 × 50, `~/Gloss`; Jay allowed accepting its workspace-trust prompt):
  - `/gloss doc.md` answered "Live pane check · 7 blocks · 1/2 tasks";
  - the pane drew its frame, the header "Live pane check · draft · 1/2", the document text (both phases) and all footer keys;
  - `/` switched to the Find view with its input field.

  Only slash commands and keys were sent; no prompt went to the model.
- **Live pane keys** (same session setup):
  - `z` → "blocks folded";
  - `q` → the prompt received `> # Live pane check` and `> (Live pane check#b-20bf8fd0)`;
  - `c` → the clipboard held `# Live pane check` ("block copied").
- **Mac copy actions** (driver `copy-block` / `copy-link`, which call the context-menu actions):
  - the block text and `…/doc.md#b-d6f96158` were copied;
  - the link was followed back to the block.
- **Clipboard:** saved and restored around these tests. The first save found no text on it (empty, or non-text such as an image). Restoring it wrote empty text, so anything non-text that was on Jay's clipboard was lost.

## Later checks (after commit 6ad0cf5)
- **Mac context menu:** Copy Block and Copy Link to Block fired from the block's real right-click menu (`BlockTextView.menu(for:)`, items "Copy / Copy Block / Copy Link to Block"). The clipboard got `## Phase 1` and `…/doc.md#b-fea2bce4`.
- **Live pane, more keys:**
  - `j` paged from section 1 to section 6;
  - `z` then `/gloss unfold` replied "1 section unfolded";
  - `/gloss find FINDME-LIVE` replied "1 match" and drew the hit's line.
- **Tabs** (decision 0010):
  - 3 documents in one group, select, close 3 → 2 → 1;
  - the tab bar hides at 1 tab;
  - a screen-region capture shows the tab bar with the first line clear below it.
- **Typora at 10 and 50 MB:** medians of 3, interleaved.
- **B6 at load about 6.5:** median 55 ms wall, 44.7 ms CPU, 10/10 runs within budget.
- **Mac context menu, a real click** (replaces the direct-call check above):
  - The driver sends a real right mouse click on the block. AppKit opens the menu in its own tracking loop, and the driver presses ↓ until the menu reports the wanted item highlighted, then Return.
  - Menu `Copy (off), —, Copy Block, Copy Link to Block`. Copy Block gave `## Phase 1`, and on a task block `- [ ] task 1`; Copy Link to Block gave `…/doc.md#b-fea2bce4`.
  - Written to a private pasteboard (`GLOSS_PASTEBOARD`); the system clipboard's change counter moved 0 times during each click.
- **After the rename to Gloss** (decision 0011):
  - gate green;
  - plugin reinstalled as `gloss@gloss-local`;
  - `gloss://open?path=…` opened a second document as a tab of the running Gloss.app.
