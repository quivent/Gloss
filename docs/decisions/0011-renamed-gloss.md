# 0011 Renamed from Lectern to Gloss

**Date:** 2026-12-04 · **Status:** accepted · **Requested by:** Jay ("I need a name change"; chose Gloss)

## Decision
The project, its app, CLI, crates, plugin and API are now **Gloss**. A gloss is a reader's note in the margin, which fits a reader whose pane sits beside the chat. Before taking the name, checked that no project, app or registry entry on this machine already uses "Gloss" (CLAUDE.md rule 5).

## What changed
| Was | Now |
| --- | --- |
| `~/Lectern` | `~/Gloss`; `~/Lectern` is a link to it while another session's old `Lectern.app` still runs from there |
| `Lectern.app`, `local.jay.lectern`, `lectern://` | `Gloss.app`, `local.jay.gloss`, `gloss://` |
| `lectern` CLI, `lectern-core`/`-cli`/`-bench` crates | `gloss`, `gloss-core`/`-cli`/`-bench` |
| C ABI `lectern_*`, `LecternDoc`, `LecternStr`, `lectern.h`; Swift `CLectern`, `LecternClient` | `gloss_*`, `GlossDoc`, `GlossStr`, `gloss.h`; `CGloss`, `GlossClient` |
| `LECTERN_*` environment variables | `GLOSS_*` |
| Plugin `lectern@lectern-local`, `/lectern`, `mcp__lectern__*` tools | `gloss@gloss-local`, `/gloss`, `mcp__gloss__*` (reinstalled for Jay) |
| `~/Library/Application Support/Lectern` (what has been seen) | `…/Gloss`; copied, so nothing read before shows as new |
| Branch `lectern-v0.1` | `gloss-v0.1` |

- **Mechanical, case-preserving swap.** No "lectern" in the repository was an ordinary word, so the swap changed meaning nowhere. Earlier records (decisions 0001–0010, bench reports, the log) now use the new name throughout.
- **Rust code keeps its existing formatting:** 191 lines out, 191 in.
- **The protocol is unchanged apart from names.** The golden transcripts and all 33 Rust test suites, the plugin tests and clippy passed without re-blessing.

## Left behind on purpose
- **The old `Lectern.app` (`~/Gloss/mac/Lectern.app`, ignored by git).** Another session still has it open. Remove it, and the `~/Lectern` link, once that app is closed.
- **`~/Library/Application Support/Lectern` and `~/Library/Caches/Lectern`,** for the same reason.
