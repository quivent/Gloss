# Lectern for Claude Code

A pane beside the chat that reads and follows the Markdown documents agents write, plus three model tools (`present`, `progress`, `outline`) and a `/lectern` command. The contract is [SPECIFICATION.md §5](../SPECIFICATION.md#5-claude-code-plugin).

## Install

For one session, from the repository root:

```bash
claude --plugin-dir ./plugin
```

To keep it installed, use the repository's local marketplace (`.claude-plugin/marketplace.json`, which lists `./plugin`):

```bash
claude plugin marketplace add ~/Lectern
claude plugin install lectern@lectern-local
```

The plugin is then read straight from `~/Lectern/plugin`. After editing it, `/reload-plugins` picks up the changes; no reinstall is needed.

The plugin needs the `lectern` binary (`tools/cargo build --release -p lectern-cli`). It looks for it in this order:

1. `$LECTERN_BIN`
2. `lectern` on `PATH`
3. `../target/release/lectern`, next to this folder
4. `~/Lectern/target/release/lectern`

If none of these works, the pane falls back to a basic view. It reads the file 32 KiB at a time, and outline, tasks, change marks and the `progress`/`outline` tools are switched off.

## Use

| | |
| --- | --- |
| `/lectern <path>` | open a file in the pane (the path is relative to the session's folder) |
| `/lectern follow` | turn follow mode on or off (the pane jumps to each change) |
| `/lectern outline` · `tasks` · `reports` | switch the view |
| `/lectern seen` | mark every block seen |
| `/lectern app` | open the document in Lectern.app |
| `/lectern close` | close the pane |

Pane hotkeys: `f` follow, `n`/`p` next/previous changed block, `o` outline, `t` tasks, `r` reports, `s` mark seen. In the basic view, `n`/`p` page through the file.

The model sees `mcp__lectern__present`, `mcp__lectern__progress` and `mcp__lectern__outline`.

## Notes

- **Tool results are JSON text.** The engine accepts only a string or content blocks as a plugin tool's result, so `present`, `progress` and `outline` return the JSON objects from SPECIFICATION §5.6 as JSON text. The model reads them the same way. Note that `claude plugin test` does not check the result's shape, so only a real session catches a mistake here.
- **MultiEdit is not in this build (2.1.336).** The edit refresh hook matches `Write`, `Edit` and `MultiEdit` by pattern, so MultiEdit is covered in a build that has it.
- **The pane leaves Markdown handling to the core.** Window requests set `front_matter: false` and `file_links: true`, so the core strips the YAML block and points relative links at `file://` URLs. Only `file://` links to `.md` files are pressable in the pane; the surface handles every other link. Images are drawn at their own block: the body is split by the blocks' `at`/`end` byte offsets. Next/previous change asks for `markdown: false`.
- **The header follows each change's `meta` (title, status).** A title given to `present` or `/lectern` is kept.

## Check

```bash
claude plugin validate plugin/
claude plugin test plugin/
tsc -p plugin/   # once a session has loaded the plugin and laid down .claude-plugin/types
```

## Files

- `hooks/register.tsx`: the hooks (session start, edit refresh, tools, command, pane)
- `hooks/lectern.ts`: state atoms and actions (open, follow, anchors, seen, toggle)
- `hooks/rpc.ts`: `lectern rpc` and `lectern subscribe` wrappers
- `hooks/view.tsx`: the pane's trees (document, outline, tasks, reports, widget)
- `hooks/register.test.tsx`: tests run by `claude plugin test`
- `types/index.d.ts`: the `$.state` contract

## Keys in the pane

| Key | Action |
| --- | --- |
| `j` / `k` | Page down / up through the whole document |
| `/` | Find (or `/lectern find <words>`) |
| `z` | Fold or unfold the topmost heading in view (`/lectern unfold` unfolds all) |
| `c` | Copy the block at the top of the view as Markdown |
| `q` | Quote that block into your prompt, with its link (`doc.md#b-<id>`) |
| `f` | Follow changes |
| `n` / `p` | Next / previous change |
| `o` / `t` / `r` | Outline, all tasks (by section), reports |
| `s` | Mark everything seen |

Links: `.md` links open in the pane. `#heading` and `#b-<id>` links move to that place. `file:line` and `#L42` links open VS Code at the line when it's installed, otherwise the file's default app. `/lectern app` opens Lectern.app at the pane's reading position.
