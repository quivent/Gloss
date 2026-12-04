// The pane's state and the actions that move it. $.state holds where the pane
// stands (§5.2), never document text; windows are fetched while drawing.

import { atom, read, update } from 'claude-code'
import type { EngineInterface, Timer } from 'claude-code'

import type { Doc, Report, View } from '../types'
import {
  LineBuffer,
  RpcError,
  basename,
  findBinary,
  isNotOpen,
  isUnknownAnchor,
  parseNotification,
  resolvePath,
  rpc,
} from './rpc'
import type {
  Backend,
  ChangeSet,
  Notification,
  OpenResult,
  OutlineResult,
  ProgressResult,
  WindowResult,
} from './rpc'

type $ = EngineInterface

export const PANE = 'lectern'
export const MAX_REPORTS = 50
export const MAX_BYTES = 60_000
export const BASIC_READ = 32_768

// Change a tag whenever the stored type changes (CLAUDE.md, §5.2).
export const docAtom = atom({ plugin: 'lectern', key: 'doc' } as const, null, { shape: 'doc-4' })
export const followAtom = atom({ plugin: 'lectern', key: 'follow' } as const, false, {
  shape: 'follow-1',
})
export const viewAtom = atom({ plugin: 'lectern', key: 'view' } as const, 'doc', { shape: 'view-2' })
export const reportsAtom = atom({ plugin: 'lectern', key: 'reports' } as const, [], {
  shape: 'reports-1',
})

/** Reads for other files (the scan wants atoms read in the file that declares them). */
export function getDoc($: $): Promise<Doc | null> {
  return read($, docAtom)
}

export function getFollow($: $): Promise<boolean> {
  return read($, followAtom)
}

export function getView($: $): Promise<View> {
  return read($, viewAtom)
}

export function getReports($: $): Promise<Report[]> {
  return read($, reportsAtom)
}

// ---------------------------------------------------------------- backend

export type Ctx = {
  /** Null in degraded mode (no `lectern` binary). */
  be: Backend | null
  cwd: string
}

let ctx: Promise<Ctx> | undefined
let streaming = false

/** Probes the binary once per module load and starts the event stream. */
export function ready($: $): Promise<Ctx> {
  ctx ??= (async () => {
    const [bin, client, cwd] = await Promise.all([findBinary($), $.session.id(), $.session.cwd()])
    const be = bin === null ? null : { bin, client }
    if (be !== null) startStream($, be)

    return { be, cwd }
  })()

  return ctx
}

export async function isDegraded($: $): Promise<boolean> {
  return (await ready($)).be === null
}

function wait($: $, ms: number): Promise<void> {
  return new Promise(resolve => {
    $.clock.after(ms, resolve)
  })
}

/**
 * One `lectern subscribe --client <session id>` for the session's life,
 * started again (with backoff) when it ends. Its lines are notifications.
 */
function startStream($: $, be: Backend): void {
  if (streaming) return
  streaming = true
  void (async () => {
    let delay = 500
    for (;;) {
      const lines = new LineBuffer()
      let isConnected = false
      try {
        const stream = $.process.spawn({ argv: [be.bin, 'subscribe', '--client', be.client] })
        for await (const piece of stream) {
          if (piece.stream !== 'stdout') continue
          for (const line of lines.push(piece.text)) {
            if (!isConnected) {
              isConnected = true
              delay = 500
              // The daemon closes a client's documents with its stream, and a
              // reload starts a new stream: open the pane's document again.
              await reattach($).catch(() => undefined)
            }
            const note = parseNotification(line)
            if (note !== undefined) await onNotification($, note).catch(() => undefined)
          }
        }
      } catch (err) {
        $.ui.log(`lectern subscribe: ${String(err)}`, { to: 'debug' })
      }
      await wait($, delay)
      delay = Math.min(delay * 2, 30_000)
    }
  })()
}

export async function onNotification($: $, note: Notification): Promise<void> {
  if (note.method === 'changed') {
    await applyChange($, note.params)
  } else if (note.method === 'seen') {
    const p = note.params
    await update($, docAtom, d =>
      d !== null && d.doc === p.doc ? { ...d, changed: p.unseen, removed: p.removed_unseen ?? d.removed ?? 0 } : d,
    )
  } else if (note.method === 'deleted') {
    await update($, docAtom, d => (d !== null && d.doc === note.params.doc ? { ...d, deleted: true as const } : d))
  } else {
    await update($, docAtom, d =>
      d !== null && d.doc === note.params.doc ? { ...d, path: note.params.path } : d,
    )
  }
}

// ---------------------------------------------------------------- anchors

function pair(p: { done: number; total: number }): [number, number] {
  return [p.done, p.total]
}

/** Where the anchor block stood at the last draw: for the removed-anchor fallback. */
let anchorIndex: { anchor: string; index: number } | undefined
/** A title `present` or the person gave: the document's own title does not replace it. */
let givenTitle: { path: string; title: string } | undefined

export function noteWindow(d: Doc, w: WindowResult): void {
  if (d.anchor !== 'tail') anchorIndex = { anchor: d.anchor, index: w.index }
}

/** The header's title: a given one stays; otherwise the document's own (front matter or first H1). */
function titleFor(d: Doc, own: string | undefined): string | undefined {
  return givenTitle?.path === d.path ? givenTitle.title : own
}

/**
 * The anchor after a change set. Follow: the change's focus, or the tail.
 * Otherwise the anchor stays; a removed anchor falls back to the block that
 * replaced it, else the block before it (by index), else the top.
 */
export function nextAnchor(d: Doc, cs: ChangeSet, follow: boolean): string {
  if (follow) {
    if (cs.tail) return 'tail'

    return cs.focus ?? d.anchor
  }
  if (!cs.removed.includes(d.anchor)) return d.anchor
  const [only] = cs.inserted
  if (cs.removed.length === 1 && cs.inserted.length === 1 && only !== undefined) return only.id
  if (anchorIndex !== undefined && anchorIndex.anchor === d.anchor) {
    return `i:${Math.max(0, anchorIndex.index - 1)}`
  }

  return 'top'
}

export async function applyChange($: $, cs: ChangeSet): Promise<void> {
  const follow = await read($, followAtom)
  await update($, docAtom, d => {
    if (d === null || d.doc !== cs.doc) return d
    const meta = cs.meta

    return {
      ...d,
      version: cs.version,
      anchor: nextAnchor(d, cs, follow),
      progress: pair(cs.progress),
      changed: cs.unseen,
      removed: cs.removed_unseen ?? 0,
      ...(meta === undefined ? {} : { title: titleFor(d, meta.title), status: meta.status, owner: meta.owner, updated: meta.updated }),
    }
  })
}

// ---------------------------------------------------------------- documents

/** Opens the current document again (after a daemon restart, or to re-read front matter). */
export async function reattach($: $): Promise<void> {
  const { be } = await ready($)
  const d = await read($, docAtom)
  if (be === null || d === null) return
  const r = await rpc<OpenResult>($, be, 'open', { path: d.path })
  await rpc($, be, 'subscribe', { doc: r.doc })
  await update($, docAtom, cur =>
    cur === null || cur.path !== d.path
      ? cur
      : {
          ...cur,
          doc: r.doc,
          version: r.version,
          title: titleFor(cur, r.title),
          status: r.status,
          owner: r.owner,
          updated: r.updated,
          progress: r.progress === undefined ? undefined : pair(r.progress),
          changed: r.unseen,
          removed: r.removed_unseen ?? 0,
        },
  )
}

/** Runs a request on the open document, opening it again once if the daemon lost it. */
export async function onDoc<T>(
  $: $,
  method: string,
  params: (d: Doc) => Record<string, unknown>,
): Promise<T> {
  const { be } = await ready($)
  if (be === null) throw new RpcError('E_DEGRADED', 'lectern binary not installed', -1)
  const d = await read($, docAtom)
  if (d === null) throw new RpcError('E_NO_DOC', 'no document is open', -1)
  try {
    return await rpc<T>($, be, method, params(d))
  } catch (err) {
    if (!isNotOpen(err)) throw err
    await reattach($)
    const again = await read($, docAtom)
    if (again === null) throw err

    return rpc<T>($, be, method, params(again))
  }
}

export type OpenOptions = {
  title?: string
  anchor?: string
  follow?: boolean
  /** The person asked (a command or a press): the pane is placed at any width. */
  isAsked: boolean
}

export type Presented = {
  opened: boolean
  placed: boolean
  blocks: number
  progress?: { done: number; total: number }
  changed?: number
}

export function docName(d: Pick<Doc, 'path' | 'title'>): string {
  return d.title ?? basename(d.path)
}

/** Opens a path in the pane: §5.4 Opening, and the core of `present`. */
export async function openPath($: $, path: string, opts: OpenOptions): Promise<Presented> {
  const { be, cwd } = await ready($)
  const abs = resolvePath(cwd, path)
  const prev = await read($, docAtom)
  let next: Doc
  let blocks = 0
  if (be === null) {
    const st = await $.fs.stat(abs)
    if (st.kind !== 'file') throw new RpcError('E_NOT_FOUND', `${abs} is not a file`, -32001)
    next = {
      path: abs,
      doc: 0,
      version: Math.floor(st.mtimeMs),
      anchor: 'o:0',
      title: opts.title,
      changed: 0,
    }
    basicHistory = []
  } else {
    const r = await rpc<OpenResult>($, be, 'open', { path: abs })
    await rpc($, be, 'subscribe', { doc: r.doc })
    if (prev !== null && prev.doc !== r.doc && prev.doc !== 0) {
      await rpc($, be, 'unsubscribe', { doc: prev.doc }).catch(() => undefined)
      await rpc($, be, 'close', { doc: prev.doc }).catch(() => undefined)
    }
    blocks = r.blocks
    givenTitle = opts.title === undefined ? undefined : { path: r.path, title: opts.title }
    next = {
      path: r.path,
      doc: r.doc,
      version: r.version,
      anchor: opts.anchor ?? (opts.follow === true ? 'tail' : 'top'),
      title: opts.title ?? r.title,
      status: r.status,
      owner: r.owner,
      updated: r.updated,
      progress: r.progress === undefined ? undefined : pair(r.progress),
      changed: r.unseen,
      removed: r.removed_unseen ?? 0,
    }
  }
  await update($, docAtom, () => next)
  await update($, viewAtom, () => 'doc' as View)
  if (opts.follow !== undefined) {
    const follow = opts.follow
    await update($, followAtom, () => follow)
  }
  const opened = await $.ui.open({
    id: PANE,
    title: docName(next),
    ...(opts.isAsked ? { focus: true as const } : {}),
  })

  return {
    opened: true,
    placed: opened.isPlaced,
    blocks,
    ...(next.progress === undefined
      ? {}
      : { progress: { done: next.progress[0], total: next.progress[1] } }),
    ...(be === null ? {} : { changed: next.changed }),
  }
}

export async function addReport($: $, report: Report): Promise<void> {
  await update($, reportsAtom, list => [report, ...list].slice(0, MAX_REPORTS))
}

export async function closeDoc($: $): Promise<void> {
  const { be } = await ready($)
  const d = await read($, docAtom)
  if (be !== null && d !== null && d.doc !== 0) {
    await rpc($, be, 'unsubscribe', { doc: d.doc }).catch(() => undefined)
    await rpc($, be, 'close', { doc: d.doc }).catch(() => undefined)
  }
  await update($, docAtom, () => null)
  await $.ui.close({ id: PANE })
}

/** `lectern rpc refresh` and apply; degraded, a new version (mtime) redraws. */
export async function refreshDoc($: $): Promise<void> {
  if (await isDegraded($)) {
    const d = await read($, docAtom)
    if (d === null) return
    const st = await $.fs.stat(d.path).catch(() => undefined)
    const version = st === undefined ? d.version + 1 : Math.floor(st.mtimeMs)
    await update($, docAtom, cur => (cur === null ? cur : { ...cur, version: Math.max(version, cur.version + 1) }))

    return
  }
  const cs = await onDoc<ChangeSet | null>($, 'refresh', d => ({ doc: d.doc }))
  if (cs !== null) await applyChange($, cs)
}

export async function setView($: $, view: View): Promise<void> {
  await update($, viewAtom, () => view)
}

export async function toggleFollow($: $): Promise<boolean> {
  const follow = await update($, followAtom, f => !f)
  if (follow) await update($, docAtom, d => (d === null ? d : { ...d, anchor: 'tail' }))

  return follow
}

export async function setAnchor($: $, anchor: string): Promise<void> {
  await update($, docAtom, d => (d === null ? d : { ...d, anchor }))
}

/** Marks blocks seen (all of them without a list) and stores the count left. */
export async function markSeen($: $, blocks?: string[]): Promise<void> {
  if (await isDegraded($)) return
  const r = await onDoc<{ changed: number }>($, 'seen', d =>
    blocks === undefined ? { doc: d.doc } : { doc: d.doc, blocks },
  )
  // Marking everything seen also clears the removed count (as the core does).
  await update($, docAtom, d => (d === null ? d : { ...d, changed: r.changed, ...(blocks === undefined ? { removed: 0 } : {}) }))
}

/**
 * The changed blocks a person can actually have read: fully inside the pane's
 * visible rows. Positions are estimated from each block's byte offsets in
 * `markdown` (source lines, wrapped at the body width), with a margin, so a
 * block below the fold or scrolled past is never marked seen by mistake.
 */
export function onScreenChanged(
  w: { markdown?: string; blocks: { id: string; changed?: true; at?: number; end?: number }[] },
  scroll: { offset: number; bodyRows: number },
  columns: number,
  headerRows: number,
): string[] {
  if (w.markdown === undefined) return []
  const bytes = new TextEncoder().encode(w.markdown)
  const dec = new TextDecoder()
  const width = Math.max(10, columns)
  const rowsOf = (upto: number): number => {
    let rows = 0
    for (const line of dec.decode(bytes.subarray(0, upto)).split('\n')) rows += Math.max(1, Math.ceil(line.length / width))
    return rows
  }
  const first = scroll.offset
  const last = scroll.offset + Math.floor(scroll.bodyRows * 0.85)
  const out: string[] = []
  for (const b of w.blocks) {
    if (b.changed !== true || b.at === undefined || b.end === undefined) continue
    const top = headerRows + rowsOf(b.at) - 1
    const bottom = headerRows + rowsOf(b.end)
    if (top >= first && bottom <= last) out.push(b.id)
  }
  return out
}

let seenTimer: { key: string; timer: Timer } | undefined

/**
 * After a block marked changed has been drawn for about a second, mark it
 * seen. Called while drawing; the write happens in the timer, after the draw.
 */
export function scheduleSeen($: $, d: Doc, ids: string[]): void {
  const key = `${d.doc}:${d.version}:${d.anchor}:${ids.join(',')}`
  if (seenTimer?.key === key) return
  seenTimer?.timer.cancel()
  seenTimer = undefined
  if (ids.length === 0) return
  seenTimer = {
    key,
    timer: $.clock.after(1000, () => {
      seenTimer = undefined
      void (async () => {
        const now = await read($, docAtom)
        if (now === null || now.doc !== d.doc || now.version !== d.version || now.anchor !== d.anchor) return
        await markSeen($, ids)
      })().catch(() => undefined)
    }),
  }
}

/** n / p: moves the anchor to the next or previous block marked changed. */
export async function jumpChange($: $, dir: 1 | -1): Promise<boolean> {
  const d = await read($, docAtom)
  if (d === null || (await isDegraded($))) return false
  let anchor = d.anchor
  for (let page = 0; page < 8; page += 1) {
    const w = await onDoc<WindowResult>($, 'window', cur => ({
      doc: cur.doc,
      anchor,
      before: dir === 1 ? 0 : 200,
      after: dir === 1 ? 200 : 0,
      markdown: false,
      front_matter: false,
    }))
    const blocks = w.blocks
    // The anchor block itself is not "next": skip it, but not the document's first block at 'top'.
    const candidates =
      dir === 1
        ? blocks.slice(anchor === 'top' && page === 0 ? 0 : 1)
        : blocks.slice(0, anchor === 'tail' ? blocks.length : -1).reverse()
    const hit = candidates.find(b => b.changed === true)
    if (hit !== undefined) {
      await setAnchor($, hit.id)

      return true
    }
    const more = dir === 1 ? w.has_after : w.has_before
    const edge = dir === 1 ? blocks.at(-1) : blocks[0]
    if (!more || edge === undefined || edge.id === anchor) break
    anchor = edge.id
  }
  $.ui.toast(dir === 1 ? 'No changed blocks below.' : 'No changed blocks above.')

  return false
}

/** Pressing a task: toggle_task with the current version; E_VERSION refreshes and says so. */
export async function toggleTask($: $, block: string, item: number, done: boolean): Promise<void> {
  try {
    const cs = await onDoc<ChangeSet>($, 'toggle_task', d => ({
      doc: d.doc,
      block,
      item,
      done,
      expect_version: d.version,
    }))
    await applyChange($, cs)
  } catch (err) {
    if (err instanceof RpcError && err.kind === 'E_VERSION') {
      await refreshDoc($).catch(() => undefined)
      $.ui.toast('The file has changed since it was drawn. Tasks reloaded; press again.')

      return
    }
    $.ui.toast(`lectern: ${err instanceof Error ? err.message : String(err)}`)
  }
}

// ---------------------------------------------------------------- windows

let windowCache: { key: string; value: WindowResult } | undefined

/**
 * The window the body draws: from the anchor, about twice the body's rows in
 * blocks, at most 60,000 bytes. With `ops`, each block carries its render ops.
 */
/** Folded headings per document (ids only; session memory, not $.state). */
const folds = new Map<number, Set<string>>()

/** Stores the fold ids in the doc state (ids only): the pane redraws, and folds survive a reload. */
export async function saveFolds($: $, doc: number, set: Set<string>): Promise<void> {
  await update($, docAtom, d => (d === null || d.doc !== doc ? d : { ...d, folds: [...set].sort() }))
}

export function foldsOf(doc: number): Set<string> {
  let s = folds.get(doc)
  if (s === undefined) {
    s = new Set()
    folds.set(doc, s)
  }
  return s
}

export async function fetchWindow($: $, d: Doc, rows: number, ops: boolean): Promise<WindowResult> {
  const blocks = Math.min(Math.max(rows * 2, 8), 400)
  const isTail = d.anchor === 'tail'
  if (!folds.has(d.doc) && d.folds !== undefined) folds.set(d.doc, new Set(d.folds))
  const fold = [...foldsOf(d.doc)].sort()
  const key = `${d.doc}:${d.version}:${d.changed}:${d.anchor}:${blocks}:${ops}:${fold.join(',')}`
  if (windowCache?.key === key) return windowCache.value
  const { be } = await ready($)
  if (be === null) throw new RpcError('E_DEGRADED', 'lectern binary not installed', -1)
  const ask = (anchor: string) =>
    rpc<WindowResult>($, be, 'window', {
      doc: d.doc,
      anchor,
      before: isTail ? blocks : 0,
      after: isTail ? 0 : blocks,
      max_bytes: MAX_BYTES,
      ops,
      front_matter: false,
      file_links: true,
      ...(fold.length > 0 ? { fold } : {}),
    })
  let w: WindowResult
  try {
    w = await ask(d.anchor)
  } catch (err) {
    if (!isUnknownAnchor(err)) throw err
    const fallback =
      anchorIndex !== undefined && anchorIndex.anchor === d.anchor ? `i:${anchorIndex.index}` : 'top'
    w = await ask(fallback)
  }
  // Keep only the folds the core applied: a jump into a folded section unfolds it.
  if (fold.length > 0 && w.folds !== undefined) {
    const kept = foldsOf(d.doc)
    for (const id of fold) if (!w.folds.includes(id)) kept.delete(id)
  }
  windowCache = { key, value: w }
  noteWindow(d, w)

  return w
}

export async function fetchOutline($: $, depth: number): Promise<OutlineResult> {
  return onDoc<OutlineResult>($, 'outline', d => ({ doc: d.doc, depth }))
}

/** For the model tools: one-shot by path (the daemon opens and closes it). */
export async function byPath<T>($: $, method: string, path: string, extra: Record<string, unknown> = {}): Promise<T> {
  const { be, cwd } = await ready($)
  if (be === null) throw new RpcError('E_DEGRADED', 'lectern binary not installed', -1)

  return rpc<T>($, be, method, { path: resolvePath(cwd, path), ...extra })
}

export type { ProgressResult, OutlineResult }

// ---------------------------------------------------------------- degraded

/** Offsets of earlier pages in the basic view, for `p`. */
let basicHistory: number[] = []
let basicNext: number | undefined

export function basicOffset(d: Doc): number {
  const m = /^o:(\d+)$/.exec(d.anchor)

  return m?.[1] === undefined ? 0 : Number(m[1])
}

/**
 * The basic view's text: 32 KiB from the byte anchor, cut back to the last
 * blank line so no paragraph is drawn half.
 */
export async function readBasic($: $, d: Doc): Promise<{ text: string; hasMore: boolean }> {
  const offset = basicOffset(d)
  const text = await $.fs.read(d.path, { offset, length: BASIC_READ })
  const bytes = new TextEncoder().encode(text).length
  const isFull = bytes >= BASIC_READ
  let shown = text
  if (isFull) {
    const cut = text.lastIndexOf('\n\n')
    if (cut > 0) shown = text.slice(0, cut + 2)
  }
  basicNext = isFull ? offset + new TextEncoder().encode(shown).length : undefined

  return { text: shown, hasMore: isFull }
}

export async function basicPage($: $, dir: 1 | -1): Promise<void> {
  const d = await read($, docAtom)
  if (d === null) return
  const at = basicOffset(d)
  if (dir === 1) {
    if (basicNext === undefined) {
      $.ui.toast('End of the document.')

      return
    }
    basicHistory.push(at)
    await setAnchor($, `o:${basicNext}`)
  } else {
    const back = basicHistory.pop() ?? 0
    await setAnchor($, `o:${back}`)
  }
}

export function relativeAge(now: number, at: number): string {
  const s = Math.max(0, Math.round((now - at) / 1000))
  if (s < 60) return `${s}s`
  if (s < 3600) return `${Math.round(s / 60)}m`
  if (s < 86400) return `${Math.round(s / 3600)}h`

  return `${Math.round(s / 86400)}d`
}
