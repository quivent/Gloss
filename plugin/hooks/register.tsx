// The lectern plugin's hooks module (SPECIFICATION §5): a pane that reads and
// follows the Markdown documents agents write, model tools to present them,
// and a /lectern command. Requests go through `lectern rpc`; events come from
// one `lectern subscribe` stream (§2). $.state holds no document text.

import type { EngineInterface, Register, RenderElement } from 'claude-code'

import type { View } from '../types'
import {
  PANE,
  addReport,
  basicPage,
  byPath,
  closeDoc,
  docName,
  fetchOutline,
  fetchWindow,
  getDoc,
  getFollow,
  getReports,
  getView,
  isDegraded,
  jumpChange,
  markSeen,
  openPath,
  readBasic,
  ready,
  reattach,
  refreshDoc,
  relativeAge,
  scheduleSeen,
  onScreenChanged,
  setAnchor,
  setView,
  toggleFollow,
  toggleTask,
} from './lectern'
import type { OutlineResult, ProgressResult } from './lectern'
import { allTasks, copyBlock, followLink, lastSearch, noteGeometry, page, quoteBlock, runSearch, toggleFold, unfoldAll } from './nav'
import { basename, isNotOpen, resolvePath } from './rpc'
import {
  DocumentBody,
  Footer,
  Header,
  OutlineList,
  ReportList,
  DocTaskList,
  SearchView,
  Widget,
} from './view'
import type { Els } from './view'

type $ = EngineInterface

const DENIED = 'lectern binary not installed'
const INLINE_ROWS = 12
/** Rows the pane draws above the document body (the header line). */
const HEADER_ROWS = 1

const PRESENT = {
  name: 'present',
  description:
    'Show a Markdown document to the person in the Lectern pane beside the chat. Call it when a ' +
    'document (a spec, plan or report) is finished or ready for review, or when you start writing ' +
    'one the person will want to watch (follow: true). Each call is recorded in the pane\'s ' +
    'reports list. The result says whether the pane is on screen (placed); when placed is false, ' +
    'tell the person they can type /lectern to view it.',
  inputSchema: {
    type: 'object',
    properties: {
      path: { type: 'string', description: 'The Markdown file, absolute or relative to the working directory.' },
      title: { type: 'string', description: 'A title for the pane and the reports list; the front-matter title or file name when left out.' },
      anchor: { type: 'string', description: 'Where to start: "top", "tail" or a block id "b-xxxxxxxx".' },
      follow: { type: 'boolean', description: 'Keep the pane on the latest change as the file is written.' },
    },
    required: ['path'],
    additionalProperties: false,
  },
  isDeferred: false,
} as const

const PROGRESS = {
  name: 'progress',
  description:
    'Task progress of a Markdown document: done and total checkboxes overall and per section. ' +
    'Call this instead of re-reading a spec or plan to see what remains.',
  inputSchema: {
    type: 'object',
    properties: {
      path: { type: 'string', description: 'The Markdown file, absolute or relative to the working directory.' },
    },
    required: ['path'],
    additionalProperties: false,
  },
  isDeferred: false,
  isReadOnly: true,
  isConcurrencySafe: true,
} as const

const OUTLINE = {
  name: 'outline',
  description:
    'The heading outline of a Markdown document, with block ids and task roll-ups per heading. ' +
    'Cheaper than reading the file when you need its structure or a block id to present at.',
  inputSchema: {
    type: 'object',
    properties: {
      path: { type: 'string', description: 'The Markdown file, absolute or relative to the working directory.' },
      depth: { type: 'integer', minimum: 1, maximum: 6, description: 'Deepest heading level to list (default 3).' },
    },
    required: ['path'],
    additionalProperties: false,
  },
  isDeferred: false,
  isReadOnly: true,
  isConcurrencySafe: true,
} as const

/**
 * A plugin tool's result reaches the model as text (the engine takes a string
 * or content blocks there), so the JSON the spec names is sent as JSON text.
 */
function answer(value: unknown): { result: string } {
  return { result: JSON.stringify(value) }
}

function message(err: unknown): string {
  return err instanceof Error ? err.message : String(err)
}

/** A press or command action: failures become a toast, never a thrown hook. */
async function act($: $, work: () => Promise<unknown>): Promise<void> {
  try {
    await work()
  } catch (err) {
    $.ui.toast(`lectern: ${message(err)}`)
  }
}

/** Whether a tool's file_path is the document the pane holds. */
async function isOpenDoc($: $, filePath: string): Promise<boolean> {
  const d = await getDoc($)
  if (d === null) return false
  const { cwd } = await ready($)
  const abs = resolvePath(cwd, filePath)
  if (abs === d.path) return true
  if (basename(abs) !== basename(d.path)) return false
  const [a, b] = await Promise.all([
    $.fs.stat(abs, { resolve: true }).catch(() => undefined),
    $.fs.stat(d.path, { resolve: true }).catch(() => undefined),
  ])

  return a?.realPath !== undefined && a.realPath === (b?.realPath ?? d.path)
}

async function press($: $, what: string): Promise<void> {
  await act($, async () => {
    const degraded = await isDegraded($)
    switch (what) {
      case 'follow':
        return toggleFollow($)
      case 'next':
        return degraded ? basicPage($, 1) : jumpChange($, 1)
      case 'prev':
        return degraded ? basicPage($, -1) : jumpChange($, -1)
      case 'seen':
        return markSeen($)
      case 'pagedown':
        return degraded ? basicPage($, 1) : page($, 1)
      case 'pageup':
        return degraded ? basicPage($, -1) : page($, -1)
      case 'find':
        return setView($, 'search')
      case 'fold':
        return degraded ? undefined : toggleFold($)
      case 'copy':
        return degraded ? undefined : copyBlock($)
      case 'quote':
        return degraded ? undefined : quoteBlock($)
      case 'doc':
      case 'outline':
      case 'tasks':
      case 'reports':
        return setView($, (what === 'doc' ? 'doc' : what) as View)
      default:
        return undefined
    }
  })
}

async function openFromPane($: $, path: string): Promise<void> {
  await act($, () => openPath($, path, { isAsked: true }))
}

/** A pressed link in the body: other documents open; `#heading` and `#b-…` move the anchor. */
async function linkFromPane($: $, href: string): Promise<void> {
  await act($, () => followLink($, href))
}

export const register: Register = on => {
  // ------------------------------------------------------------ session.start
  on('session.start', async ($, e, next) => {
    const started = await next(e)
    await $.command.register({
      name: 'lectern',
      description: 'Read a Markdown file in the Lectern pane: /lectern <path> | find <words> | follow | outline | tasks | reports | unfold | app | seen | close',
      argumentHint: '[path | find <words> | follow | outline | tasks | reports | unfold | app | seen | close]',
    })
    await $.tool.register(PRESENT)
    await $.tool.register(PROGRESS)
    await $.tool.register(OUTLINE)
    await ready($)

    return started
  })

  // ------------------------------------------------------------ tool.call
  // Keep the pane current before the edit's result reaches the transcript.
  on('tool.call', { tool: /^(Write|Edit|MultiEdit)$/ }, async ($, e, next) => {
    const ran = await next(e)
    const filePath = (e as { file_path?: unknown }).file_path
    if (typeof filePath === 'string' && ran.deny === undefined) {
      try {
        if (await isOpenDoc($, filePath)) await refreshDoc($)
      } catch (err) {
        $.ui.log(`lectern refresh: ${message(err)}`, { to: 'debug' })
      }
    }

    return ran
  }).catch(($, e, next) => next(e))

  // ------------------------------------------------------------ model tools
  on('tool.run', { tool: 'mcp__lectern__present' }, async ($, e) => {
    const path = e.path
    if (typeof path !== 'string' || path === '') return { deny: 'present needs a path' }
    const title = typeof e.title === 'string' && e.title !== '' ? e.title : undefined
    const anchor = typeof e.anchor === 'string' && e.anchor !== '' ? e.anchor : undefined
    const follow = typeof e.follow === 'boolean' ? e.follow : undefined
    try {
      const shown = await openPath($, path, { title, anchor, follow, isAsked: false })
      const d = await getDoc($)
      const name = title ?? (d === null ? basename(path) : docName(d))
      await addReport($, { path: d?.path ?? path, title: name, at: await $.clock.now() })
      if (!shown.placed) $.ui.toast(`Report ready: ${name} · /lectern to view`)

      return answer(shown)
    } catch (err) {
      return { deny: `lectern: ${message(err)}` }
    }
  }).catch(($, e, next) => (next.called ? next(e) : { deny: 'lectern: present failed' }))

  on('tool.run', { tool: 'mcp__lectern__progress' }, async ($, e) => {
    if (await isDegraded($)) return { deny: DENIED }
    const path = e.path
    if (typeof path !== 'string' || path === '') return { deny: 'progress needs a path' }
    try {
      return answer(await byPath<ProgressResult>($, 'progress', path))
    } catch (err) {
      return { deny: `lectern: ${message(err)}` }
    }
  }).catch(($, e, next) => (next.called ? next(e) : { deny: 'lectern: progress failed' }))

  on('tool.run', { tool: 'mcp__lectern__outline' }, async ($, e) => {
    if (await isDegraded($)) return { deny: DENIED }
    const path = e.path
    if (typeof path !== 'string' || path === '') return { deny: 'outline needs a path' }
    const depth = typeof e.depth === 'number' && e.depth >= 1 ? Math.min(6, Math.floor(e.depth)) : 3
    try {
      return answer(await byPath<OutlineResult>($, 'outline', path, { depth }))
    } catch (err) {
      return { deny: `lectern: ${message(err)}` }
    }
  }).catch(($, e, next) => (next.called ? next(e) : { deny: 'lectern: outline failed' }))

  // ------------------------------------------------------------ /lectern
  on('command.run', { command: 'lectern' }, async ($, e) => {
    const arg = e.args.trim()
    const show = async () => {
      const d = await getDoc($)
      await $.ui.open({ id: PANE, title: d === null ? 'Lectern' : docName(d), focus: true })
    }
    try {
      if (arg.startsWith('find ') || arg === 'find') {
        if (await isDegraded($)) return { text: `Lectern: search needs the lectern binary (${DENIED}).` }
        const q = arg.slice(4).trim()
        if (q === '') {
          await setView($, 'search')
          await show()
          return { text: 'Lectern: type in the Find field.' }
        }
        const n = await runSearch($, q)
        await show()
        return { text: `Lectern: ${n} match${n === 1 ? '' : 'es'} for “${q}”.` }
      }
      switch (arg) {
        case '': {
          const d = await getDoc($)
          if (d === null) await setView($, 'reports')
          await show()

          return { text: d === null ? 'Lectern: no document open; showing reports.' : `Lectern: ${docName(d)}` }
        }
        case 'follow': {
          const isOn = await toggleFollow($)
          await show()

          return { text: `Lectern: follow ${isOn ? 'on' : 'off'}.` }
        }
        case 'outline':
        case 'tasks':
        case 'reports':
          await setView($, arg)
          await show()

          return { text: `Lectern: ${arg}.` }
        case 'unfold': {
          const n = await unfoldAll($)
          return { text: `Lectern: ${n} section${n === 1 ? '' : 's'} unfolded.` }
        }
        case 'seen': {
          if (await isDegraded($)) return { text: `Lectern: change marks need the lectern binary (${DENIED}).` }
          await markSeen($)

          return { text: 'Lectern: every block marked seen.' }
        }
        case 'close':
          await closeDoc($)

          return { text: 'Lectern: closed.' }
        case 'app': {
          const d = await getDoc($)
          const { be } = await ready($)
          if (d === null) return { text: 'Lectern: no document open. /lectern <path> opens one.' }
          if (be === null) return { text: `Lectern: ${DENIED}.` }
          // Opens at the pane's reading position (lectern:// URL inside `lectern open --anchor`).
          const at = d.anchor === 'top' ? [] : ['--anchor', d.anchor]
          const ran = await $.process.run([be.bin, 'open', d.path, ...at], { timeoutMs: 15_000 })
          if (ran.exitCode !== 0) {
            const why = (ran.stderr.trim().split('\n').at(-1) ?? '').replace(/^lectern:\s*/, '')
            $.ui.toast(`Lectern.app: ${why || `exit ${ran.exitCode}`}`)

            return { text: `Lectern.app did not open: ${why || `exit ${ran.exitCode}`}` }
          }

          return { text: `Lectern.app: ${docName(d)}` }
        }
        default: {
          const shown = await openPath($, arg, { isAsked: true })
          const d = await getDoc($)

          return {
            text: `Lectern: ${d === null ? arg : docName(d)} · ${shown.blocks} blocks` +
              (shown.progress === undefined ? '' : ` · ${shown.progress.done}/${shown.progress.total} tasks`),
          }
        }
      }
    } catch (err) {
      return { text: `Lectern: ${message(err)}` }
    }
  })

  // ------------------------------------------------------------ the pane
  on('ui.render', { component: 'Pane', requestId: 'lectern' }, async ($, e) => {
    const table = $.ui.resolve(e)
    const els: Els = {
      Box: table.Box,
      Text: table.Text,
      Button: table.Button,
      Markdown: table.Markdown,
      Progress: table.Progress,
      Input: 'Input' in table ? table.Input : undefined,
      // Only the terminal draws Image, and every other surface Svg (Elements).
      Image: e.surface === 'terminal' && 'Image' in table ? table.Image : undefined,
      Svg: e.surface !== 'terminal' && 'Svg' in table ? table.Svg : undefined,
    }
    const { Box, Markdown, Text } = els
    const [d, follow, view, reports, c] = await Promise.all([
      getDoc($),
      getFollow($),
      getView($),
      getReports($),
      ready($),
    ])
    const name = d === null ? 'Lectern' : docName(d)
    if (e.props.placement === 'widget') return Widget(els, name, d)

    const degraded = c.be === null
    const isInline = e.props.placement === 'inline'
    const rows = Math.max(4, isInline ? Math.min(e.props.scroll.bodyRows, INLINE_ROWS) : e.props.scroll.bodyRows)
    noteGeometry(rows, e.props.bodyColumns)
    const footer = Footer(els, { view, isDegraded: degraded, follow, press: what => press($, what) })

    let body: RenderElement
    if (view === 'reports') {
      body = ReportList(els, reports, await $.clock.now(), relativeAge, r => openFromPane($, r.path))
    } else if (d === null) {
      body = <Text dimColor>No document open. /lectern &lt;path&gt; opens one; /lectern reports lists what agents presented.</Text>
    } else if (c.be === null) {
      if (view !== 'doc') {
        body = <Text dimColor>The {view} view needs the lectern binary ({DENIED}).</Text>
      } else {
        try {
          const basic = await readBasic($, d)
          body = (
            <Box flexDirection="column">
              <Markdown key="body" text={basic.text.trim() === '' ? '(empty)' : basic.text} />
              {basic.hasMore && <Text dimColor>… n for the next page</Text>}
            </Box>
          )
        } catch (err) {
          body = <Text dimColor>Cannot read {d.path}: {message(err)}</Text>
        }
      }
    } else {
      const be = c.be
      try {
        if (view === 'outline') {
          const outline = await fetchOutline($, 6)
          body = OutlineList(els, outline.headings, async id => {
            await setAnchor($, id)
            await setView($, 'doc')
          })
        } else if (view === 'tasks') {
          // The whole document's tasks (the window held only what was in view).
          body = DocTaskList(els, await allTasks($), t => toggleTask($, t.block, t.item, !t.done))
        } else if (view === 'search') {
          body = SearchView(
            els,
            lastSearch(d.doc),
            q => act($, () => runSearch($, q)),
            async block => {
              await setAnchor($, block)
              await setView($, 'doc')
            },
          )
        } else {
          const w = await fetchWindow($, d, rows, false)
          // Only blocks fully on screen count as read (audit 2026-12-04).
          scheduleSeen($, d, onScreenChanged(w, e.props.scroll, e.props.bodyColumns, HEADER_ROWS))
          body = await DocumentBody($, els, {
            doc: d,
            window: w,
            columns: e.props.bodyColumns,
            be,
            onLink: href => linkFromPane($, href),
          })
        }
      } catch (err) {
        if (isNotOpen(err)) {
          // A render never writes state: open the document again after this draw.
          $.clock.after(0, () => void reattach($).catch(() => undefined))
          body = <Text dimColor>Opening {name} again…</Text>
        } else {
          body = <Text dimColor>lectern: {message(err)}</Text>
        }
      }
    }

    return (
      <Box flexDirection="column">
        {Header(els, name, { doc: d ?? emptyDoc, follow, isDegraded: degraded && d !== null })}
        {isInline ? (
          <Box flexDirection="column" height={INLINE_ROWS} overflow="hidden">
            {body}
          </Box>
        ) : (
          body
        )}
        {footer}
      </Box>
    )
  })
}

const emptyDoc = { path: '', doc: 0, version: 0, anchor: 'top', changed: 0 }

