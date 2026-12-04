# 0007 Fixes from the outside audit

**Date:** 2026-12-04 · **Status:** accepted · **Spec:** §2, §4.6, §4.11, §6.1, §8 · **Source:** a fresh, read-only reviewer audited the repository (summary in `docs/log.md`)

| Finding (confirmed in code) | Fix | Proof |
| --- | --- | --- |
| One panic left the daemon dead: no `catch_unwind`, `.lock().unwrap()` everywhere. A trigger: `%` before a non-ASCII character in a link, which the decoder sliced mid-character. | `Server::handle` catches panics per request (`E_INTERNAL`). The daemon's locks recover from poisoning; the watcher loop catches panics. `percent_decode` works on bytes. | `render::tests::percent_decode_never_splits_characters`; `cli/tests/daemon.rs` serves the old crash input; `core/tests/fuzz.rs` |
| No fuzzing despite the spec's claim | Seeded fuzzing of every method with hostile documents and parameters; any `E_INTERNAL` fails | 120,000 requests clean. It found and fixed an overflow in `search` (a match before the first block). |
| The pane marked unseen blocks as seen | Only blocks fully inside the pane's visible rows (estimated from `at`/`end`, 15% margin) | plugin test "only blocks fully on screen are marked seen" |
| Two processes overwrote each other's seen store | Merge on write under `flock`; the writer adopts the merged set; live sync through the daemon's watcher and `lectern_sync_seen`; change detected by inode + mtime | `core/tests/seen_store.rs`, `cli/tests/daemon.rs`, a live Mac ⇄ daemon check |
| Deletions vanished without a trace | `removed_unseen` in ChangeSets, `open` and both headers, cleared by "mark all seen" | tests above; the Mac header showed "1 removed" |
| `open_path` swallowed a refresh's change set | Routed through `refresh_doc`, so subscribers are told | protocol paths now take `notices` |
| Writes: a race between the check and the rename; offsets taken from lossy text; `set_status` re-encoded the file | Byte-level patches, verified mark bytes, CRLF kept, a fingerprint re-check just before the rename | `core/tests/writes.rs` (6 cases) |
| §8 claimed `getpeereid`, but `same_user` returned `true` | Real `getpeereid` check against `getuid()`. The socket folder is named with `getuid()`, no longer with the owner of `$HOME`. | `cli/tests/daemon.rs` connects as the same user |
| Doc drift (TextKit 2, "seven methods", 500 ms, feature table all ✓) | Corrected. INTENT's table now shows ✓ / ◐ / ✗ honestly. | — |

## Not fixed here (feature work, tracked in `docs/log.md`)
- The pane can't scroll past its window, has no search, and its tasks view shows only the window's tasks.
- `#heading` and `file:line` links don't work.
- Copy-block links can't be followed back, and there's no folding.
- Owner and updated aren't shown in the headers.
