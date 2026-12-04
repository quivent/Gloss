import { expect, mock, test } from 'claude-code/testing'
import type { On } from 'claude-code'

import type { Doc } from '../types'

// Nothing sits beneath the plugin in a test: the hooks below stand for the
// engine and for the `lectern` binary (one-shot `rpc`, the `subscribe` stream).

const BIN = '/opt/lectern/bin/lectern'
const CWD = '/work'
const PATH = '/work/docs/plan.md'
const DOC = 7

const PANE = {
  plugin: 'lectern',
  component: 'Pane',
  requestId: 'lectern',
  props: {
    title: 'Migration plan',
    isFocused: true,
    bodyColumns: 60,
    placement: 'dock',
    scroll: { offset: 0, bodyRows: 20 },
    view: {},
  },
} as const

type Call = { method: string; params: Record<string, unknown> }

function ran(stdout: string, exitCode = 0, stderr = '') {
  return { exitCode, stdout, stderr, isStdoutTruncated: false, isStderrTruncated: false }
}

const LIST_OPS = [
  ['s', 'list'],
  ['s', 'item'], ['task', true, 0], ['t', 'parse'], ['e', 'item'],
  ['s', 'item'], ['task', false, 1], ['t', 'index'], ['e', 'item'],
  ['e', 'list'],
]

const LINK_OPS = [
  ['s', 'p'], ['t', 'See '],
  ['s', 'link', { href: 'other.md', title: '' }], ['t', 'next'], ['e', 'link'], ['t', ' and '],
  ['s', 'link', { href: 'https://example.com', title: '' }], ['t', 'web'], ['e', 'link'], ['t', '.'],
  ['e', 'p'],
]

/**
 * The fake `window`: blocks with their text, joined as the core joins them,
 * `at`/`end` as UTF-8 byte offsets, relative links pointed at file: URLs when
 * asked (`file_links`), and the block list alone for `markdown: false`.
 */
function windowOf(params: Record<string, unknown>, version: number, changed: readonly string[]) {
  const ops = params.ops === true
  const links = params.file_links === true
  const parts = [
    { id: 'b-head', kind: 'heading', level: 2, text: '## Phase 1 · café', ops: [['s', 'h2'], ['t', 'Phase 1 · café'], ['e', 'h2']] },
    { id: 'b-list', kind: 'list', tasks: [1, 2], text: '- [x] parse\n- [ ] index', ops: LIST_OPS },
    { id: 'b-img', kind: 'paragraph', text: `![chart](${links ? 'file:///work/docs/chart.png' : 'chart.png'})`, ops: [] },
    { id: 'b-para', kind: 'paragraph', text: `See [next](${links ? 'file:///work/docs/other.md' : 'other.md'}) and [web](https://example.com) and [up](${links ? 'file:///work/docs/plan.md#phase-1' : '#phase-1'}) and [code](${links ? 'file:///work/src/x.rs:42' : '../src/x.rs:42'}).`, ops: LINK_OPS },
  ]
  const fold = (params.fold as string[] | undefined) ?? []
  if (fold.includes('b-head')) parts.splice(1)
  const enc = new TextEncoder()
  let at = 0
  const blocks = parts.map(({ text, ops: blockOps, ...block }) => {
    const size = enc.encode(text).length
    const placed = { ...block, bytes: size, ...(fold.includes(block.id) ? { folded: 3 } : {}), ...(changed.includes(block.id) ? { changed: true } : {}), ...(params.markdown === false ? {} : { at, end: at + size }), ...(ops ? { ops: blockOps } : {}) }
    at += size + 2

    return placed
  })
  const head = { doc: DOC, version, anchor: 'b-head', index: 0, count: 4, has_before: false, has_after: false, blocks, ...(fold.length > 0 ? { folds: fold.filter(f => f === 'b-head') } : {}) }
  if (params.markdown === false) return head

  return {
    ...head,
    markdown: parts.map(p => p.text).join('\n\n'),
    refs: '',
    images: [{ block: 'b-img', src: 'chart.png', alt: 'chart', remote: false, path: '/work/docs/chart.png', width: 640, height: 320, format: 'png' }],
  }
}

/** The engine's answers every test needs, and a session started. */
function engine(on: On, env: Record<string, string>) {
  const clock = mock.clock(on, { now: 1_000_000 })
  mock.env(on, env)
  const toasts: string[] = []
  const opened: { id: string; title?: string }[] = []
  const placement = { isPlaced: true }
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('session.id', () => ({ value: 'session-1' }))
  on('session.cwd', () => ({ value: CWD }))
  on('command.register', (_, e) => ({ value: { command: e.name } }))
  on('tool.register', (_, e) => ({ value: { tool: `mcp__lectern__${e.name}` } }))
  on('ui.open', (_, e) => {
    opened.push({ id: e.id, title: e.title })

    return {
      value: placement.isPlaced ? { isPlaced: true as const } : { isPlaced: false as const, reason: 'narrow: 90 of 144 columns' },
    }
  })
  on('ui.toast', (_, e) => {
    toasts.push(e.text)

    return { value: undefined }
  })
  on('ui.log', () => ({ value: undefined }))
  on('fs.stat', () => ({ value: { kind: 'file' as const, size: 40, mtimeMs: 5_000, isLink: false } }))

  return { clock, toasts, opened, placement }
}

/** A `lectern` that answers from memory, and its notification stream. */
function lectern(on: On, opts: { toggle?: 'stale'; changed?: string[] } = {}) {
  const calls: Call[] = []
  const queue: string[] = []
  // What the fake daemon knows of the file: `open` answers it, a change moves it.
  let version = 1
  let progress = { done: 1, total: 2 }
  let unseen = 0
  let removedUnseen = 0
  let meta: { title?: string; status?: string } = { title: 'Migration plan', status: 'in-progress' }

  on('process.run', (_, e) => {
    const [bin, cmd, ...rest] = e.argv
    // Opening a file outside Lectern (the default app, or an editor at a line).
    if (bin === 'open' || bin?.endsWith('/code') === true) {
      calls.push({ method: 'exec', params: { argv: e.argv } })
      return { value: ran('') }
    }
    if (bin !== BIN) return { deny: `${bin}: not found` }
    if (cmd === '--version') return { value: ran('lectern 0.1.0 (protocol 1)\n') }
    if (cmd === 'open') {
      calls.push({ method: 'app', params: { argv: e.argv } })
      return { value: ran('') }
    }
    if (cmd !== 'rpc') return { value: ran('', 1, 'unexpected') }
    const method = rest[2] ?? ''
    const params = JSON.parse(rest[3] ?? '{}') as Record<string, unknown>
    calls.push({ method, params })
    const answer = (value: unknown) => ({ value: ran(JSON.stringify(value)) })
    switch (method) {
      case 'open':
        return answer({
          doc: DOC, path: PATH, version, blocks: 4, bytes: 60, ...meta, progress, unseen, removed_unseen: removedUnseen, mapped: false,
        })
      case 'window':
        return answer(windowOf(params, version, opts.changed ?? []))
      case 'toggle_task':
        if (opts.toggle === 'stale') {
          return {
            value: ran('', 2, JSON.stringify({ code: -32002, message: 'E_VERSION: the document changed; refresh and retry', data: { name: 'E_VERSION' } })),
          }
        }
        version += 1
        return answer({ doc: DOC, version, removed: [], inserted: [], changed: ['b-list'], tail: false, focus: 'b-list', progress: { done: 2, total: 2 }, unseen: 1 })
      case 'block':
        return answer({ id: params.block, text: '## Phase 1 · café' })
      case 'tasks':
        return answer({
          done: 1, total: 2,
          tasks: [
            { block: 'b-list', item: 0, done: true, text: 'parse', heading: 'Phase 1 · café' },
            { block: 'b-list', item: 1, done: false, text: 'index', heading: 'Phase 1 · café' },
          ],
        })
      case 'search':
        return answer({ hits: [{ block: 'b-para', offset: 4, context: 'See next and web.' }], cont: null })
      case 'refresh':
        version += 1
        return answer({ doc: DOC, version, removed: [], inserted: [], changed: ['b-list'], tail: false, focus: 'b-list', progress: { done: 1, total: 2 }, unseen: 1 })
      case 'outline':
        return answer({ headings: [{ id: 'b-head', level: 2, text: 'Phase 1', done: 1, total: 2 }] })
      case 'seen':
        return answer({ changed: 0 })
      case 'progress':
        return answer({ done: 1, total: 2, sections: [{ heading: 'Phase 1', level: 2, done: 1, total: 2 }] })
      default:
        return answer(true)
    }
  })

  // Each run of `lectern subscribe` hands up what is queued and ends; the
  // plugin starts it again after its backoff, which the mocked clock holds
  // until the test advances it. (A stream held open would keep the test's
  // event loop from settling.)
  on('process.spawn', async function* () {
    yield { stream: 'stdout' as const, text: '{"id":0,"jsonrpc":"2.0","result":true}\n' }
    for (let line = queue.shift(); line !== undefined; line = queue.shift()) {
      // Pieces are not line-aligned: send each line in two.
      yield { stream: 'stdout' as const, text: line.slice(0, 9) }
      yield { stream: 'stdout' as const, text: `${line.slice(9)}\n` }
    }

    return { value: { code: 0, signal: null } }
  })

  return {
    calls,
    notify(method: string, params: { doc?: number; version?: number; progress?: typeof progress; unseen?: number; removed_unseen?: number; meta?: typeof meta }) {
      version = params.version ?? version
      meta = params.meta ?? meta
      progress = params.progress ?? progress
      unseen = params.unseen ?? unseen
      removedUnseen = params.removed_unseen ?? removedUnseen
      queue.push(JSON.stringify({ jsonrpc: '2.0', method, params }))
    },
  }
}

/** What the plugin last stored under a state key, as the test's hook beneath it heard. */
function stateOf(on: On) {
  const last = new Map<string, unknown>()
  const docs: (Doc | null)[] = []
  on('state.set', { plugin: 'lectern' }, (_, e, next) => {
    const value = (e.value as { value?: unknown } | undefined)?.value
    last.set(e.key, value)
    if (e.key === 'doc') docs.push(value as Doc | null)

    return next(e)
  })

  return {
    doc: () => (last.get('doc') ?? null) as Doc | null,
    /** Every doc value written, oldest first. */
    docs: () => docs,
    reports: () => (last.get('reports') ?? []) as { title: string }[],
  }
}

const changeSet = (over: Record<string, unknown>) => ({
  doc: DOC, version: 2, removed: [], inserted: [], changed: ['b-list'], tail: false,
  focus: 'b-list', progress: { done: 2, total: 2 }, unseen: 1, ...over,
})

test('present opens the pane and records a report; unplaced it raises a toast', async ($, on) => {
  const eng = engine(on, { LECTERN_BIN: BIN })
  const st = stateOf(on)
  const bin = lectern(on)
  await $.session.start({ cwd: CWD, surface: 'terminal', isInteractive: true })

  const shown = await $.tool.call({ tool: 'mcp__lectern__present', path: 'docs/plan.md' })
  expect(JSON.parse(String(shown.result))).toMatchObject({ opened: true, placed: true, blocks: 4, progress: { done: 1, total: 2 } })
  expect(eng.opened).toContainEqual({ id: 'lectern', title: 'Migration plan' })
  expect(bin.calls.map(c => c.method)).toContain('subscribe')
  expect((st.doc())?.path).toBe(PATH)

  for (const surface of ['terminal', 'desktop'] as const) {
    const ui = await $.ui.mount({ ...PANE, surface })
    expect((await ui.find({ type: 'Text', text: /Migration plan · in-progress · 1\/2/ }))).toBeDefined()
    expect((await ui.find({ key: 'body' }))?.text).toContain('Phase 1')
    await ui.unmount()
  }

  eng.placement.isPlaced = false
  const waiting = await $.tool.call({ tool: 'mcp__lectern__present', path: PATH, title: 'Plan v2' })
  expect(JSON.parse(String(waiting.result))).toMatchObject({ opened: true, placed: false })
  expect(eng.toasts).toContain('Report ready: Plan v2 · /lectern to view')
  expect(st.reports().map(r => r.title)).toEqual(['Plan v2', 'Migration plan'])
})

test('a ChangeSet notification updates the doc state and the header', async ($, on) => {
  const eng = engine(on, { LECTERN_BIN: BIN })
  const st = stateOf(on)
  const bin = lectern(on)
  await $.session.start({ cwd: CWD, surface: 'terminal', isInteractive: true })
  await $.tool.call({ tool: 'mcp__lectern__present', path: PATH })

  bin.notify('changed', changeSet({ meta: { title: 'Migration plan v2', status: 'done' } }))
  await eng.clock.advance(60_000)

  expect(st.doc()).toMatchObject({ version: 2, progress: [2, 2], changed: 1, anchor: 'top', title: 'Migration plan v2', status: 'done' })
  // The change set's own meta set the header, not a later open.
  expect(st.docs().find(d => d?.version === 2)).toMatchObject({ title: 'Migration plan v2', status: 'done' })
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  expect(await ui.find({ type: 'Text', text: 'Migration plan v2 · done · 2/2 · ● 1 changed' })).toBeDefined()
  await ui.unmount()

  bin.notify('deleted', { doc: DOC })
  await eng.clock.advance(60_000)
  expect((st.doc())?.deleted).toBe(true)
})

test('follow moves the anchor to the focus or the tail; without it the anchor stays', async ($, on) => {
  const eng = engine(on, { LECTERN_BIN: BIN })
  const st = stateOf(on)
  const bin = lectern(on)
  await $.session.start({ cwd: CWD, surface: 'terminal', isInteractive: true })
  await $.tool.call({ tool: 'mcp__lectern__present', path: PATH, anchor: 'b-head' })

  bin.notify('changed', changeSet({ focus: 'b-new' }))
  await eng.clock.advance(60_000)
  expect((st.doc())?.anchor).toBe('b-head')

  await $.command.run({ command: 'lectern', args: 'follow', origin: { kind: 'composer' }, presentation: { isFullscreen: true, columns: 160 } })
  bin.notify('changed', changeSet({ version: 3, focus: 'b-new' }))
  await eng.clock.advance(60_000)
  expect((st.doc())?.anchor).toBe('b-new')

  bin.notify('changed', changeSet({ version: 4, focus: 'b-last', tail: true }))
  await eng.clock.advance(60_000)
  expect((st.doc())?.anchor).toBe('tail')
})

test('a task pressed against a stale version refreshes and shows a toast', async ($, on) => {
  const eng = engine(on, { LECTERN_BIN: BIN })
  const st = stateOf(on)
  const bin = lectern(on, { toggle: 'stale' })
  await $.session.start({ cwd: CWD, surface: 'terminal', isInteractive: true })
  await $.tool.call({ tool: 'mcp__lectern__present', path: PATH })

  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'tasks' })
  expect((await ui.find({ key: 'task:b-list:1' }))?.text).toContain('☐ index')
  await ui.press({ key: 'task:b-list:1' })

  const toggle = bin.calls.find(c => c.method === 'toggle_task')
  expect(toggle?.params).toMatchObject({ doc: DOC, block: 'b-list', item: 1, done: true, expect_version: 1 })
  expect(bin.calls.map(c => c.method)).toContain('refresh')
  expect(eng.toasts.some(t => /file has changed/.test(t))).toBe(true)
  expect(st.doc()?.version).toBe(2)
  await ui.unmount()
})

test('without the binary the pane is a basic view and the tools deny', async ($, on) => {
  const eng = engine(on, {})
  on('process.run', (_, e) => ({ deny: `${e.argv[0]}: not found` }))
  on('fs.read', () => ({ value: '# Plan\n\nThe first paragraph.\n\n- [ ] a task\n' }))
  await $.session.start({ cwd: CWD, surface: 'terminal', isInteractive: true })

  const shown = await $.tool.call({ tool: 'mcp__lectern__present', path: 'docs/plan.md' })
  expect(JSON.parse(String(shown.result))).toMatchObject({ opened: true, placed: true })
  expect(eng.opened.at(-1)?.id).toBe('lectern')

  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  expect(await ui.find({ type: 'Text', text: 'plan.md · basic view (lectern not installed)' })).toBeDefined()
  expect((await ui.find({ key: 'body' }))?.text).toContain('The first paragraph.')
  expect(await ui.find({ key: 'tasks' })).toBeUndefined()
  await ui.unmount()

  const progress = await $.tool.call({ tool: 'mcp__lectern__progress', path: PATH })
  expect(JSON.stringify(progress)).toContain('lectern binary not installed')
})

test('an edit of the open file refreshes the pane; the outline moves the anchor', async ($, on) => {
  const eng = engine(on, { LECTERN_BIN: BIN })
  const st = stateOf(on)
  const bin = lectern(on)
  on('tool.call', { tool: 'Write' }, () => ({ result: {} }))
  await $.session.start({ cwd: CWD, surface: 'terminal', isInteractive: true })
  await $.tool.call({ tool: 'mcp__lectern__present', path: PATH })

  await $.tool.call({ tool: 'Write', file_path: PATH, content: '# changed' })
  expect(bin.calls.map(c => c.method)).toContain('refresh')
  expect(st.doc()).toMatchObject({ version: 2, changed: 1 })

  await $.tool.call({ tool: 'Write', file_path: '/work/other.md', content: 'x' })
  expect(bin.calls.filter(c => c.method === 'refresh')).toHaveLength(1)

  for (const surface of ['terminal', 'desktop'] as const) {
    const ui = await $.ui.mount({ ...PANE, surface })
    await ui.press({ key: 'outline' })
    expect((await ui.find({ key: 'h:b-head' }))?.text).toContain('Phase 1')
    await ui.press({ key: 'h:b-head' })
    expect(st.doc()?.anchor).toBe('b-head')
    expect(await ui.find({ key: 'body' })).toBeDefined()
    await ui.unmount()
  }

  const widget = await $.ui.mount({ ...PANE, surface: 'desktop', props: { ...PANE.props, placement: 'widget' } })
  expect(await widget.find({ type: 'Button' })).toBeUndefined()
  expect(await widget.find({ type: 'Text', text: 'Migration plan' })).toBeDefined()
  await widget.unmount()
  void eng
})

test('a relative .md link is pressable and opens in the pane; other links are left to the surface', async ($, on) => {
  engine(on, { LECTERN_BIN: BIN })
  const bin = lectern(on)
  await $.session.start({ cwd: CWD, surface: 'terminal', isInteractive: true })
  await $.tool.call({ tool: 'mcp__lectern__present', path: PATH })

  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  const body = await ui.find({ key: 'body:b-para' })
  expect(body?.props.pressableLinks).toEqual(['file:///work/docs/other.md', 'file:///work/docs/plan.md#phase-1', 'file:///work/src/x.rs:42'])
  expect(body?.text).toContain('[web](https://example.com)')
  await ui.press({ key: 'body:b-para', link: { href: 'file:///work/docs/other.md' } })
  expect(bin.calls.filter(c => c.method === 'open').map(c => c.params.path)).toContain('/work/docs/other.md')
  await ui.unmount()
})

test('the body asks the core for file links without front matter, and draws each image at its block', async ($, on) => {
  engine(on, { LECTERN_BIN: BIN })
  const bin = lectern(on)
  await $.session.start({ cwd: CWD, surface: 'terminal', isInteractive: true })
  await $.tool.call({ tool: 'mcp__lectern__present', path: PATH })

  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  const asked = bin.calls.filter(c => c.method === 'window').at(-1)?.params
  expect(asked).toMatchObject({ front_matter: false, file_links: true, ops: false, max_bytes: 60000 })
  const drawn = (await ui.findAll({})).filter(el => el.type === 'Markdown' || el.type === 'Image')
  expect(drawn.map(el => `${el.type}:${el.key}`)).toEqual(['Markdown:body', 'Image:img:b-img:chart.png', 'Markdown:body:b-para'])
  expect(drawn[0]?.text).toBe('## Phase 1 · café\n\n- [x] parse\n- [ ] index\n\n![chart](file:///work/docs/chart.png)')
  expect(drawn[1]?.props.source).toEqual({ file: '/work/docs/chart.png', format: 'png', generation: 5000 })
  expect(drawn[0]?.props.pressableLinks).toEqual([])
  await ui.unmount()

  const desk = await $.ui.mount({ ...PANE, surface: 'desktop' })
  expect(await desk.find({ type: 'Image' })).toBeUndefined()
  expect(await desk.find({ type: 'Text', text: '[image: chart]' })).toBeDefined()
  await desk.unmount()
})

test('next change walks the block list without markdown', async ($, on) => {
  engine(on, { LECTERN_BIN: BIN })
  const st = stateOf(on)
  const bin = lectern(on, { changed: ['b-para'] })
  await $.session.start({ cwd: CWD, surface: 'terminal', isInteractive: true })
  await $.tool.call({ tool: 'mcp__lectern__present', path: PATH, anchor: 'b-head' })

  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'next' })
  expect(st.doc()?.anchor).toBe('b-para')
  const nav = bin.calls.filter(c => c.method === 'window' && c.params.markdown === false)
  expect(nav.length).toBeGreaterThan(0)
  await ui.unmount()
})

test('only blocks fully on screen are marked seen (never ones below the fold)', async ($, on) => {
  const eng = engine(on, { LECTERN_BIN: BIN })
  // The last block (b-para) is changed; the pane shows 3 body rows, then 20.
  const bin = lectern(on, { changed: ['b-para'] })
  await $.session.start({ cwd: CWD, surface: 'terminal', isInteractive: true })
  await $.tool.call({ tool: 'mcp__lectern__present', path: PATH })

  const small = await $.ui.mount({ ...PANE, props: { ...PANE.props, scroll: { offset: 0, bodyRows: 3 } }, surface: 'terminal' })
  await eng.clock.advance(1_500)
  await small.unmount()
  expect(bin.calls.filter(c => c.method === 'seen')).toHaveLength(0)

  const tall = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await eng.clock.advance(1_500)
  await tall.unmount()
  const seen = bin.calls.filter(c => c.method === 'seen')
  expect(seen).toHaveLength(1)
  expect(seen[0]?.params.blocks).toEqual(['b-para'])
})

test('marks from Lectern.app arrive as seen notifications; removals show until seen', async ($, on) => {
  const eng = engine(on, { LECTERN_BIN: BIN })
  const st = stateOf(on)
  const bin = lectern(on)
  await $.session.start({ cwd: CWD, surface: 'terminal', isInteractive: true })
  await $.tool.call({ tool: 'mcp__lectern__present', path: PATH })

  bin.notify('changed', changeSet({ removed: ['b-old1', 'b-old2'], removed_unseen: 2 }))
  await eng.clock.advance(60_000)
  expect(st.doc()).toMatchObject({ changed: 1, removed: 2 })
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  expect(await ui.find({ type: 'Text', text: 'Migration plan · in-progress · 2/2 · ● 1 changed · 2 removed' })).toBeDefined()
  await ui.unmount()

  bin.notify('seen', { doc: DOC, unseen: 0, removed_unseen: 2 })
  await eng.clock.advance(60_000)
  expect(st.doc()).toMatchObject({ changed: 0, removed: 2 })
})

test('j pages down past the window, find searches the document, a #heading link moves the anchor', async ($, on) => {
  const eng = engine(on, { LECTERN_BIN: BIN })
  const st = stateOf(on)
  const bin = lectern(on)
  await $.session.start({ cwd: CWD, surface: 'terminal', isInteractive: true })
  await $.tool.call({ tool: 'mcp__lectern__present', path: PATH })

  // A short pane: the heading and the list fit, so j anchors on the next block.
  const ui = await $.ui.mount({ ...PANE, props: { ...PANE.props, scroll: { offset: 0, bodyRows: 5 } }, surface: 'terminal' })
  await ui.press({ key: 'pagedown' })
  await eng.clock.advance(100)
  expect(st.doc()?.anchor).not.toBe('top')
  expect(['b-list', 'b-img', 'b-para']).toContain(st.doc()?.anchor)
  await ui.unmount()

  // /lectern find runs the core search and shows the hits; a hit jumps there.
  const r = await $.command.run({ command: 'lectern', args: 'find next', origin: { kind: 'composer' }, presentation: { isFullscreen: true, columns: 160 } })
  expect(String(r.text)).toContain('1 match')
  expect(bin.calls.find(c => c.method === 'search')?.params.query).toBe('next')
  const found = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await found.press({ key: 'hit:0' })
  await eng.clock.advance(100)
  expect(st.doc()?.anchor).toBe('b-para')
  await found.unmount()

  // A link to a heading in this document moves the anchor to its slug.
  const body = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await body.press({ key: 'body:b-para', link: { href: 'file:///work/docs/plan.md#phase-1' } })
  await eng.clock.advance(100)
  expect(st.doc()?.anchor).toBe('h:phase-1')
  await body.unmount()
})

test('z folds the top heading through the core; c copies and q quotes the top block; /lectern app opens at the anchor', async ($, on) => {
  const eng = engine(on, { LECTERN_BIN: BIN })
  const st = stateOf(on)
  const bin = lectern(on)
  const copied: string[] = []
  const filled: string[] = []
  on('ui.copy', (_, e) => {
    copied.push(e.text)
    return { value: { isCopied: true as const } }
  })
  on('prompt.fill', (_, e) => {
    filled.push(e.text)
    return { isFilled: true as const }
  })
  await $.session.start({ cwd: CWD, surface: 'terminal', isInteractive: true })
  await $.tool.call({ tool: 'mcp__lectern__present', path: PATH })

  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'fold' })
  await eng.clock.advance(100)
  expect(st.doc()?.folds).toEqual(['b-head'])
  await ui.unmount()
  const folded = await $.ui.mount({ ...PANE, surface: 'terminal' })
  const sent = bin.calls.filter(c => c.method === 'window').at(-1)
  expect(sent?.params.fold).toEqual(['b-head'])
  expect(await folded.find({ type: 'Markdown', text: /▸ 3 blocks folded/ })).toBeDefined()
  await folded.press({ key: 'copy' })
  await folded.press({ key: 'quote' })
  await eng.clock.advance(100)
  expect(copied).toEqual(['## Phase 1 · café'])
  expect(filled[0]).toContain('> ## Phase 1 · café')
  expect(filled[0]).toContain('#b-head)')
  await folded.unmount()

  const r = await $.command.run({ command: 'lectern', args: 'unfold', origin: { kind: 'composer' }, presentation: { isFullscreen: true, columns: 160 } })
  expect(String(r.text)).toContain('1 section unfolded')
  expect(st.doc()?.folds).toEqual([])

  await $.ui.mount({ ...PANE, props: { ...PANE.props, scroll: { offset: 0, bodyRows: 5 } }, surface: 'terminal' }).then(async u => {
    await u.press({ key: 'pagedown' })
    await u.unmount()
  })
  await eng.clock.advance(100)
  await $.command.run({ command: 'lectern', args: 'app', origin: { kind: 'composer' }, presentation: { isFullscreen: true, columns: 160 } })
  const app = bin.calls.find(c => c.method === 'app')
  expect(app?.params.argv).toContain('--anchor')
})

test('a link to a source file with a line opens the file outside Lectern', async ($, on) => {
  const eng = engine(on, { LECTERN_BIN: BIN })
  const bin = lectern(on)
  await $.session.start({ cwd: CWD, surface: 'terminal', isInteractive: true })
  await $.tool.call({ tool: 'mcp__lectern__present', path: PATH })
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await ui.press({ key: 'body:b-para', link: { href: 'file:///work/docs/other.md' } })
  await eng.clock.advance(100)
  const before = bin.calls.filter(c => c.method === 'exec').length
  await ui.unmount()
  const again = await $.ui.mount({ ...PANE, surface: 'terminal' })
  await again.press({ key: 'body:b-para', link: { href: 'file:///work/src/x.rs:42' } })
  await eng.clock.advance(100)
  await again.unmount()
  const exec = bin.calls.filter(c => c.method === 'exec').slice(before)
  expect(exec.length).toBeGreaterThan(0)
  const argv = exec[0]?.params.argv as string[]
  // fs.stat says every path exists in this fake, so the editor branch is taken.
  expect(argv.at(-1)).toBe('/work/src/x.rs:42')
})
