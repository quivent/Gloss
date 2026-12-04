// lectern rpc / subscribe wrappers (SPECIFICATION §2, §6.1).
//
// Requests are one-shot `lectern rpc --client <id> <method> <json>` runs;
// events come from one long-lived `lectern subscribe --client <id>` stream.
// Nothing here parses Markdown: every structure comes from the core.

import type { EngineInterface } from 'claude-code'

type $ = EngineInterface

export type Progress = { done: number; total: number }

export type ChangeSet = {
  doc: number
  version: number
  removed: string[]
  inserted: { id: string; after: string | null }[]
  changed: string[]
  tail: boolean
  focus?: string | null
  progress: Progress
  unseen: number
  /** Blocks removed since everything was last marked seen. */
  removed_unseen?: number
  /** Front matter and first H1 after the change. */
  meta?: Meta
}

export type Meta = {
  title?: string
  status?: string
  owner?: string
  updated?: string
  progress?: string
}

export type OpenResult = {
  doc: number
  path: string
  version: number
  blocks: number
  bytes: number
  title?: string
  status?: string
  owner?: string
  updated?: string
  progress?: Progress
  unseen: number
  removed_unseen?: number
  mapped: boolean
}

export type Op = readonly unknown[]

export type WindowBlock = {
  id: string
  kind: string
  level?: number
  tasks?: [number, number]
  changed?: true
  bytes: number
  /** Blocks hidden under this heading (its section is folded). */
  folded?: number
  /** UTF-8 byte offsets of the block within the window's `markdown`. */
  at?: number
  end?: number
  ops?: Op[]
}

export type WindowImage = {
  block: string
  src: string
  alt: string
  remote: boolean
  path: string | null
  width: number | null
  height: number | null
  format: string | null
}

export type WindowResult = {
  doc: number
  version: number
  anchor: string
  index: number
  count: number
  blocks: WindowBlock[]
  /** Absent with `markdown: false` (the block list alone), as are `refs` and `images`. */
  markdown?: string
  refs?: string
  has_before: boolean
  has_after: boolean
  images?: WindowImage[]
  /** The folds the core applied (a fold whose section holds the anchor is dropped). */
  folds?: string[]
}

export type Heading = { id: string; level: number; text: string; done?: number; total?: number }
export type OutlineResult = { headings: Heading[] }
export type ProgressResult = Progress & {
  sections: { heading: string; level: number; done: number; total: number }[]
}

/** An error the daemon answered with (`lectern rpc` exit 2). */
export class RpcError extends Error {
  readonly kind: string
  readonly code: number

  constructor(kind: string, message: string, code: number) {
    super(message)
    this.kind = kind
    this.code = code
  }
}

export type Backend = { bin: string; client: string }

/** One request through the daemon. Resolves the `result`, rejects with RpcError. */
export async function rpc<T>(
  $: $,
  be: Backend,
  method: string,
  params: Record<string, unknown>,
): Promise<T> {
  const ran = await $.process.run(
    [be.bin, 'rpc', '--client', be.client, method, JSON.stringify(params)],
    { timeoutMs: 15_000 },
  )

  if (ran.exitCode === 0) {
    return JSON.parse(ran.stdout) as T
  }
  let kind = 'E_INTERNAL'
  let message = (ran.stderr || ran.stdout).trim() || `lectern rpc ${method} exited ${ran.exitCode}`
  let code = -1
  try {
    const err = JSON.parse(ran.stderr.trim() || ran.stdout.trim()) as {
      code?: number
      message?: string
      data?: { name?: string }
    }
    kind = err.data?.name ?? kind
    message = err.message ?? message
    code = err.code ?? code
  } catch {
    // not JSON: keep the raw text
  }
  throw new RpcError(kind, message, code)
}

/** True when the daemon no longer holds the document (its client stream ended). */
export function isNotOpen(err: unknown): boolean {
  return err instanceof RpcError && err.kind === 'E_PROTOCOL' && /not open/.test(err.message)
}

export function isUnknownAnchor(err: unknown): boolean {
  return err instanceof RpcError && err.kind === 'E_PROTOCOL' && /anchor/.test(err.message)
}

/** `lectern --version` answers `lectern 0.1.0 (protocol 1)`. */
async function probe($: $, bin: string): Promise<boolean> {
  try {
    const ran = await $.process.run([bin, '--version'], { timeoutMs: 5_000 })

    return ran.exitCode === 0 && /^lectern \S+ \(protocol 1\)/.test(ran.stdout.trim())
  } catch {
    return false
  }
}

/**
 * The binary: env LECTERN_BIN, then `lectern` on PATH, then the build beside
 * this plugin (../target/release/lectern) and ~/Lectern/target/release/lectern.
 * Null when none answers: the pane runs in degraded mode.
 */
export async function findBinary($: $): Promise<string | null> {
  const fromEnv = await $.env.get('LECTERN_BIN')
  const home = await $.env.get('HOME')
  const root = $.plugin.root.replace(/\/+$/, '')
  const candidates = [
    fromEnv,
    'lectern',
    `${root.replace(/\/[^/]+$/, '')}/target/release/lectern`,
    home === undefined ? undefined : `${home}/Lectern/target/release/lectern`,
  ]
  const seen = new Set<string>()
  for (const bin of candidates) {
    if (bin === undefined || bin === '' || seen.has(bin)) continue
    seen.add(bin)
    if (await probe($, bin)) return bin
  }

  return null
}

/** A notification line of `lectern subscribe`. */
export type Notification =
  | { method: 'changed'; params: ChangeSet }
  | { method: 'deleted'; params: { doc: number } }
  /** Another process (Lectern.app) marked blocks seen. */
  | { method: 'seen'; params: { doc: number; unseen: number; removed_unseen?: number } }
  | { method: 'moved'; params: { doc: number; path: string } }

/** Splits stream pieces into lines (pieces are not line-aligned). */
export class LineBuffer {
  private rest = ''

  push(text: string): string[] {
    const all = this.rest + text
    const parts = all.split('\n')
    this.rest = parts.pop() ?? ''

    return parts.map(line => line.trim()).filter(line => line !== '')
  }
}

export function parseNotification(line: string): Notification | undefined {
  try {
    const msg = JSON.parse(line) as { method?: string; params?: unknown }
    if (msg.method === 'changed' || msg.method === 'deleted' || msg.method === 'moved') {
      return msg as Notification
    }
  } catch {
    // a line that is not JSON is ignored
  }

  return undefined
}

// ---------------------------------------------------------------- paths

export function basename(path: string): string {
  const trimmed = path.replace(/\/+$/, '')

  return trimmed.slice(trimmed.lastIndexOf('/') + 1) || trimmed
}

/** Resolves `path` against `base` (both POSIX), folding `.` and `..`. */
export function resolvePath(base: string, path: string): string {
  const joined = path.startsWith('/') ? path : `${base.replace(/\/+$/, '')}/${path}`
  const out: string[] = []
  for (const part of joined.split('/')) {
    if (part === '' || part === '.') continue
    if (part === '..') out.pop()
    else out.push(part)
  }

  return `/${out.join('/')}`
}

/** The path of a `file:` URL, fragment dropped; undefined for anything else. */
export function pathOfFileUrl(href: string): string | undefined {
  if (!href.startsWith('file://')) return undefined
  const bare = href.slice('file://'.length).replace(/[#?].*$/, '')
  try {
    return decodeURIComponent(bare)
  } catch {
    return bare
  }
}
