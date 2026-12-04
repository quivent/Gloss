# Gloss

*Formerly Lectern (renamed 2026-12-04, [decision 0011](docs/decisions/0011-renamed-gloss.md)).*

A minimalist Markdown reader built to show documents while agents are still writing them.

Gloss keeps a small index of the document instead of the whole rendered document. It renders only the blocks in view and reparses only the part of the file that changed. One Rust core serves three frontends:

- **Gloss for Mac**: a quiet native reader (AppKit) that follows a file as it grows.
- **The Gloss plugin for Claude Code**: a pane beside the chat. It shows the spec or report an agent is writing, updates as the agent writes, and lets you tick tasks off.
- **The Gloss API**: a C ABI and a newline-delimited JSON-RPC protocol. Another application can embed the reader with a few dozen lines of code.

> Status: **v0.1 (spec v0.3), built 2026-12-04.** The core, CLI and daemon, protocol, reference clients and benchmark are done and tested; the plugin and Mac app are in `plugin/` and `mac/`. Where it stands, with measurements, is in [docs/log.md](docs/log.md). The budget table in [SPECIFICATION.md §7](SPECIFICATION.md#7-performance-and-memory-budgets) marks what is measured and what is still a target.

## Why

Markdown readers usually load the whole file into a string, then build a rendered copy of all of it (an attributed string, a DOM in a WebView), so memory grows with the file, not with what is on screen. Gloss's reference is Typora: its feel is the design bar, and its measured memory, speed and largest comfortable file are the numbers to beat. Many also reload the whole document on every change. Agent workflows produce documents that are long, grow line by line and are rewritten in place, and that makes the cost obvious. Gloss's design and the targets it is measured against are in [PURPOSE.md](PURPOSE.md) and [SPECIFICATION.md §7](SPECIFICATION.md#7-performance-and-memory-budgets).

## Documentation suite

| File | What it holds |
| --- | --- |
| [PURPOSE.md](PURPOSE.md) | Mission, the problem, value, success metrics |
| [INTENT.md](INTENT.md) | Users, use cases, interaction flows, quality bar |
| [CONCEPTS.md](CONCEPTS.md) | Vocabulary: block index, window, restart point, follow mode, … |
| [METHODS.md](METHODS.md) | How it is built, tested, measured and released |
| [SPECIFICATION.md](SPECIFICATION.md) | The technical contract: architecture, data model, API, plugin, budgets |
| [CLAUDE.md](CLAUDE.md) | Rules for AI agents working on this repository |

## Planned layout

```
Gloss/
├── core/       gloss-core: Rust library (block index, windowing, incremental update, C ABI)
├── cli/        gloss: CLI + daemon (open, outline, progress, serve --stdio | --socket)
├── mac/        Gloss.app: Swift/AppKit reader that links gloss-core as a static library
├── plugin/     Claude Code plugin "gloss": pane, slash commands, model tools
├── clients/    thin protocol clients: ts/, python/, swift/
├── bench/      black-box harness (memory, latency, capacity) for any app; Typora reference runs
└── docs/       bench reports, protocol changelog, decisions
```

## Quick start (target workflow)

Requirements: macOS 14+, Rust 1.80+, Swift 6, Claude Code 2.1+.

```bash
# build the core and CLI (tools/cargo: see CLAUDE.md rule 8)
tools/cargo build --release -p gloss-cli
export PATH="$PWD/target/release:$PATH"     # or copy target/release/gloss onto your PATH

# read a file in the terminal tools
gloss outline SPEC.md            # heading tree with task progress
gloss progress SPEC.md           # 18/42 tasks done, per section
gloss cat SPEC.md --window 120:160

# the Mac app
./mac/build.sh && open mac/Gloss.app --args SPEC.md

# the Claude Code plugin, during development
claude --plugin-dir ./plugin
#   then in the session:  /gloss SPEC.md     /gloss follow     /gloss reports
```

An agent in a session with the plugin can call `gloss_present` to put its report in front of you. It can call `gloss_progress` to see how much of a spec is done without reading the whole file again. See [SPECIFICATION.md §5](SPECIFICATION.md#5-claude-code-plugin).

## Embedding (thin API)

```bash
gloss serve --stdio        # JSON-RPC 2.0, one message per line
```

```json
{"jsonrpc":"2.0","id":1,"method":"open","params":{"path":"/abs/SPEC.md"}}
{"jsonrpc":"2.0","id":2,"method":"window","params":{"doc":1,"anchor":"top","blocks":40}}
```

Or link `libgloss_core.a` and include `gloss.h`. See [SPECIFICATION.md §6](SPECIFICATION.md#6-thin-api).

Gloss is unrelated to Folio (`~/enigma`, the design workshop) and to Markup (`~/Markup`). See [PURPOSE.md](PURPOSE.md#related-projects).

## Contributing

Read [METHODS.md](METHODS.md) first. Memory and latency budgets are tests, not aspirations. A change that breaks a budget does not merge unless it raises the budget with a recorded reason. Agents also follow [CLAUDE.md](CLAUDE.md).

## License

All rights reserved (Jay's decision, 2026-12-04). There is no licence file, and the plugin is not for submission to the plugin directory.
