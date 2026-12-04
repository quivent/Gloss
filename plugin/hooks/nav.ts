// Moving through the whole document in the pane: pages, search, all tasks,
// heading and block links. Results that hold document text (search hits,
// task texts) live in this module's memory only, never in $.state.

import type { EngineInterface } from 'claude-code'

import { docAtom, docName, fetchWindow, foldsOf, getDoc, onDoc, openPath, saveFolds, setAnchor, setView } from './lectern'
import { pathOfFileUrl } from './rpc'
import type { WindowResult } from './rpc'

type $ = EngineInterface

// ---------------------------------------------------------------- geometry

/** The pane's last drawn size, for paging (kept by the render hook). */
let geometry = { rows: 20, columns: 60 }

export function noteGeometry(rows: number, columns: number): void {
  geometry = { rows: Math.max(4, rows), columns: Math.max(10, columns) }
}

/** How many of the window's blocks fit in `rows` rows of `columns` columns. */
export function blocksThatFit(w: WindowResult, rows: number, columns: number): number {
  if (w.markdown === undefined) return Math.max(1, Math.floor(rows / 3))
  const bytes = new TextEncoder().encode(w.markdown)
  const dec = new TextDecoder()
  let used = 0
  let n = 0
  for (const b of w.blocks) {
    if (b.at === undefined || b.end === undefined) break
    let r = 1 // the blank line between blocks
    for (const line of dec.decode(bytes.subarray(b.at, b.end)).split('\n')) r += Math.max(1, Math.ceil(line.length / columns))
    if (used + r > rows && n > 0) break
    used += r
    n += 1
  }

  return Math.max(1, n)
}

/** Pages the anchor by about one screen: down to the first block that did not fit, up by as many. */
export async function page($: $, dir: 1 | -1): Promise<void> {
  const d = await getDoc($)
  if (d === null) return
  const w = await fetchWindow($, d, geometry.rows, false)
  const fit = blocksThatFit(w, geometry.rows - 1, geometry.columns)
  if (dir === 1) {
    const next = w.blocks[fit]
    if (next !== undefined) await setAnchor($, next.id)
    else if (w.has_after) await setAnchor($, `i:${w.index + w.blocks.length}`)
  } else {
    await setAnchor($, `i:${Math.max(0, w.index - fit)}`)
  }
}

// ---------------------------------------------------------------- search

export type Hit = { block: string; offset: number; context: string }

/** The last search, for the search view (document text: module memory only). */
let search: { doc: number; version: number; query: string; hits: Hit[]; more: boolean } | undefined

export function lastSearch(doc: number): typeof search {
  return search?.doc === doc ? search : undefined
}

export async function runSearch($: $, query: string): Promise<number> {
  const d = await getDoc($)
  const q = query.trim()
  if (d === null || q === '') {
    search = undefined
    return 0
  }
  const r = await onDoc<{ hits: Hit[]; cont: number | null }>($, 'search', x => ({ doc: x.doc, query: q, limit: 200 }))
  search = { doc: d.doc, version: d.version, query: q, hits: r.hits, more: r.cont !== null }
  await setView($, 'search')

  return r.hits.length
}

// ---------------------------------------------------------------- tasks

export type DocTask = { block: string; item: number; done: boolean; text: string; heading: string }

export async function allTasks($: $): Promise<{ done: number; total: number; tasks: DocTask[] }> {
  return onDoc($, 'tasks', d => ({ doc: d.doc }))
}

// ---------------------------------------------------------------- links

/** A file: URL's fragment as an anchor: `b-…` stays a block id, anything else is a heading slug. */
export function anchorOfFragment(href: string): string | undefined {
  const i = href.indexOf('#')
  if (i < 0 || i === href.length - 1) return undefined
  const frag = href.slice(i + 1)

  return /^b-[0-9a-f]{8}$/.test(frag) ? frag : `h:${frag}`
}

/** Follows a pressed file: link: a fragment in this document moves the anchor; another document opens, then moves. */
export async function followLink($: $, href: string): Promise<void> {
  const path = pathOfFileUrl(href)
  if (path === undefined) return
  if (!/\.(md|markdown|mdown)$/i.test(path.replace(/:\d+(:\d+)?$/, ''))) {
    await openInEditor($, path, href)
    return
  }
  const anchor = anchorOfFragment(href)
  const d = await getDoc($)
  const same = d !== null && (await samePath($, d.path, path))
  if (!same) await openPath($, path, { isAsked: true })
  if (anchor !== undefined) {
    await setAnchor($, anchor)
    await setView($, 'doc')
  }
}

async function samePath($: $, a: string, b: string): Promise<boolean> {
  if (a === b) return true
  const [x, y] = await Promise.all([$.fs.stat(a, { resolve: true }).catch(() => undefined), $.fs.stat(b, { resolve: true }).catch(() => undefined)])

  return x?.realPath !== undefined && x.realPath === y?.realPath
}

// ---------------------------------------------------------------- other files

const EDITORS = ['/usr/local/bin/code', '/opt/homebrew/bin/code', '/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code']

/** `src/x.rs:42` or `x.rs#L42`: VS Code at the line when it is installed, else the file's default app. */
export async function openInEditor($: $, rawPath: string, href: string): Promise<void> {
  let path = rawPath
  let line: number | undefined
  const m = /:(\d+)(:\d+)?$/.exec(path)
  if (m !== null) {
    line = Number(m[1])
    path = path.slice(0, m.index)
  }
  const frag = /#L(\d+)$/.exec(href)
  if (line === undefined && frag !== null) line = Number(frag[1])
  let editor: string | undefined
  if (line !== undefined) {
    for (const e of EDITORS) {
      if (await $.fs.stat(e).then(() => true, () => false)) {
        editor = e
        break
      }
    }
  }
  const argv = editor !== undefined && line !== undefined ? [editor, '-g', `${path}:${line}`] : ['open', path]
  const ran = await $.process.run(argv, { timeoutMs: 10_000 })
  if (ran.exitCode !== 0) $.ui.toast(`lectern: could not open ${path}`)
}

// ---------------------------------------------------------------- folding, copy, quote

/** The topmost heading in view: folds it, or unfolds it when it is folded. */
export async function toggleFold($: $): Promise<string | undefined> {
  const d = await getDoc($)
  if (d === null) return undefined
  const w = await fetchWindow($, d, geometry.rows, false)
  const head = w.blocks.find(b => b.kind === 'heading')
  if (head === undefined) {
    $.ui.toast('lectern: no heading in view to fold')
    return undefined
  }
  const set = foldsOf(d.doc)
  if (set.has(head.id)) set.delete(head.id)
  else set.add(head.id)
  await saveFolds($, d.doc, set)
  return head.id
}

export async function unfoldAll($: $): Promise<number> {
  const d = await getDoc($)
  if (d === null) return 0
  const set = foldsOf(d.doc)
  const n = set.size
  set.clear()
  await saveFolds($, d.doc, set)
  return n
}

/** The block at the top of the view, as written. */
async function topBlock($: $): Promise<{ id: string; text: string; name: string } | undefined> {
  const d = await getDoc($)
  if (d === null) return undefined
  const w = await fetchWindow($, d, geometry.rows, false)
  const first = w.blocks[0]
  if (first === undefined) return undefined
  const r = await onDoc<{ id: string; text: string }>($, 'block', x => ({ doc: x.doc, block: first.id }))
  return { id: r.id, text: r.text, name: docName(d) }
}

export async function copyBlock($: $): Promise<void> {
  const b = await topBlock($)
  if (b === undefined) return
  const r = await $.ui.copy({ text: b.text })
  $.ui.toast(r.isCopied ? 'lectern: block copied' : `lectern: copy failed (${r.reason})`)
}

/** Puts the block at the top of the view into the prompt as a quote, with where it came from. */
export async function quoteBlock($: $): Promise<void> {
  const b = await topBlock($)
  if (b === undefined) return
  const quoted = b.text.split('\n').map(l => (l === '' ? '>' : `> ${l}`)).join('\n')
  await $.prompt.fill({ text: `${quoted}\n> (${b.name}#${b.id})\n\n`, mode: 'insert' })
}

export { docAtom }
