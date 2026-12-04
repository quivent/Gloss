// Pane trees: document, outline, tasks, reports, widget (SPECIFICATION §5.4).

import type { Elements, EngineInterface, RenderElement } from 'claude-code'

import type { Doc, Report, View } from '../types'
import { basename, pathOfFileUrl } from './rpc'
import type { Backend, Heading, Op, WindowBlock, WindowImage, WindowResult } from './rpc'

type $ = EngineInterface
type T = Elements['terminal']

/** The elements every surface has, plus the picture elements where the surface has them. */
export type Els = {
  Box: T['Box']
  Text: T['Text']
  Button: T['Button']
  Markdown: T['Markdown']
  Progress: T['Progress']
  Input?: T['Input']
  Image?: T['Image']
  Svg?: Elements['desktop']['Svg']
}

export const SVG_LIMIT = 131_072
const MAX_IMAGES = 4

// ---------------------------------------------------------------- header

export type HeaderInfo = {
  doc: Doc
  follow: boolean
  isDegraded: boolean
}

/** `name · status · done/total · ● n changed · follow` */
export function headerText(name: string, info: HeaderInfo): string {
  if (info.isDegraded) return `${name} · basic view (lectern not installed)`
  const { doc } = info
  const parts = [name]
  if (doc.status !== undefined && doc.status !== '') parts.push(doc.status)
  if (doc.owner !== undefined && doc.owner !== '') parts.push(doc.owner)
  if (doc.updated !== undefined && doc.updated !== '') parts.push(`updated ${doc.updated}`)
  if (doc.progress !== undefined && doc.progress[1] > 0) parts.push(`${doc.progress[0]}/${doc.progress[1]}`)
  if (doc.changed > 0) parts.push(`● ${doc.changed} changed`)
  if ((doc.removed ?? 0) > 0) parts.push(`${doc.removed} removed`)
  if (info.follow) parts.push('follow')
  if (doc.deleted === true) parts.push('deleted')

  return parts.join(' · ')
}

export function Header(els: Els, name: string, info: HeaderInfo): RenderElement {
  const { Text } = els

  return (
    <Text bold wrap="truncate-end">
      {headerText(name, info)}
    </Text>
  )
}

// ---------------------------------------------------------------- widget

/** The desktop's minimized widget: title and progress only. */
export function Widget(els: Els, name: string, doc: Doc | null): RenderElement {
  const { Box, Text, Progress } = els
  const progress = doc?.progress

  return (
    <Box flexDirection="column">
      <Text bold wrap="truncate-end">
        {name}
      </Text>
      {progress !== undefined && progress[1] > 0 && (
        <Progress
          label={name}
          value={progress[0]}
          max={progress[1]}
          valueText={`${progress[0]} of ${progress[1]}`}
        />
      )}
    </Box>
  )
}

// ---------------------------------------------------------------- footer

export type FooterActions = {
  view: View
  isDegraded: boolean
  follow: boolean
  press: (what: string) => Promise<unknown>
}

export function Footer(els: Els, f: FooterActions): RenderElement {
  const { Box, Button } = els
  const b = (key: string, hotkey: string, label: string) => (
    <Button key={key} plain hotkey={hotkey} label={label} onPress={() => f.press(key)} />
  )
  if (f.isDegraded) {
    return (
      <Box flexDirection="row" flexWrap="wrap" columnGap={2}>
        {b('next', 'n', 'next page')}
        {b('prev', 'p', 'previous page')}
        {f.view === 'reports' ? b('doc', 'd', 'document') : b('reports', 'r', 'reports')}
      </Box>
    )
  }

  return (
    <Box flexDirection="row" flexWrap="wrap" columnGap={2}>
      {b('pagedown', 'j', 'page ↓')}
      {b('pageup', 'k', 'page ↑')}
      {f.view === 'search' ? b('doc', '/', 'document') : b('find', '/', 'find')}
      {b('fold', 'z', 'fold')}
      {b('copy', 'c', 'copy block')}
      {b('quote', 'q', 'quote')}
      {b('follow', 'f', f.follow ? 'follow ✓' : 'follow')}
      {b('next', 'n', 'next change')}
      {b('prev', 'p', 'previous')}
      {f.view === 'outline' ? b('doc', 'o', 'document') : b('outline', 'o', 'outline')}
      {f.view === 'tasks' ? b('doc', 't', 'document') : b('tasks', 't', 'tasks')}
      {f.view === 'reports' ? b('doc', 'r', 'document') : b('reports', 'r', 'reports')}
      {b('seen', 's', 'mark seen')}
    </Box>
  )
}

// ---------------------------------------------------------------- document

/**
 * The `file:` links to Markdown files in a text the core wrote with
 * `file_links: true` (it points every relative link at its file). Only these
 * are pressed in the pane; every other link stays the surface's.
 */
export function markdownFileLinks(text: string): string[] {
  const out = new Set<string>()
  // Image targets are drawn, not followed: leave them out.
  const links = text.replace(/!\[[^\]]*\]\([^)]*\)/g, '')
  for (const url of links.match(/file:\/\/[^\s)>"']+/g) ?? []) {
    if (pathOfFileUrl(url) !== undefined) out.add(url)
    if (out.size >= 256) break
  }

  return [...out]
}

/** A run of the body: a slice of the window's markdown, then the images of its last block. */
export type Run = { key: string; text: string; images: WindowImage[] }

/**
 * Splits the window's markdown after each block that holds an image, by the
 * blocks' `at`/`end` UTF-8 byte offsets, so each picture is drawn at its block.
 * `refs` joins the last run.
 */
export function runsOf(w: WindowResult): Run[] {
  const markdown = w.markdown ?? ''
  const images = w.images ?? []
  const bytes = new TextEncoder().encode(markdown)
  const decode = (from: number, to: number) => new TextDecoder().decode(bytes.subarray(from, to))
  const byBlock = new Map<string, WindowImage[]>()
  for (const img of images) byBlock.set(img.block, [...(byBlock.get(img.block) ?? []), img])

  const runs: Run[] = []
  let cur = ''
  let from = 0
  let first: string | undefined
  for (const block of w.blocks) {
    if (block.at === undefined || block.end === undefined) continue
    first ??= block.id
    cur += decode(from, block.end)
    // A folded section: the core skipped its blocks; say so under the heading.
    if (block.folded !== undefined && block.folded > 0) cur += `\n\n*▸ ${block.folded} block${block.folded === 1 ? '' : 's'} folded (z)*`
    from = block.end
    const held = byBlock.get(block.id)
    if (held === undefined) continue
    runs.push({ key: runs.length === 0 ? 'body' : `body:${first}`, text: cur.trim(), images: held })
    cur = ''
    first = undefined
  }
  const rest = (cur + decode(from, bytes.length)).trim()
  const refs = (w.refs ?? '').trim()
  const tail = [rest, refs].filter(t => t !== '').join('\n\n')
  if (tail !== '' || runs.length === 0) {
    runs.push({ key: runs.length === 0 ? 'body' : `body:${first ?? 'end'}`, text: tail, images: [] })
  }

  return runs
}

export type DocBody = {
  doc: Doc
  window: WindowResult
  columns: number
  be: Backend
  /** A pressed file: link, fragment kept (`#heading-slug`, `#b-<id>`). */
  onLink: (href: string) => Promise<unknown>
}

export async function DocumentBody($: $, els: Els, b: DocBody): Promise<RenderElement> {
  const { Box, Markdown, Text } = els
  const runs = runsOf(b.window)
  let budget = MAX_IMAGES
  const parts: RenderElement[] = []
  for (const run of runs) {
    if (run.text !== '') {
      parts.push(
        <Markdown
          key={run.key}
          text={run.text}
          pressableLinks={markdownFileLinks(run.text)}
          onLinkPress={link => (pathOfFileUrl(link.href) === undefined ? undefined : b.onLink(link.href))}
        />,
      )
    }
    for (const img of run.images) {
      parts.push(budget > 0 ? await Picture($, els, img, b) : <Text dimColor>{`[image: ${img.alt}]`}</Text>)
      budget -= 1
    }
  }

  return (
    <Box flexDirection="column">
      {parts.length === 0 ? <Text dimColor>(empty)</Text> : parts}
    </Box>
  )
}

/**
 * One image of the window: a local PNG drawn by the terminal from its file,
 * other local rasters through `lectern thumb`, local SVG with `Svg`, and
 * remote images as their alt text (they are never fetched).
 */
async function Picture($: $, els: Els, img: WindowImage, b: DocBody): Promise<RenderElement> {
  const { Text } = els
  const alt = img.alt.trim() === '' ? basename(img.src) : img.alt
  if (img.remote) return <Text dimColor>{`[image: ${alt} · remote]`}</Text>
  if (img.path === null) return <Text dimColor>{`[image: ${alt} · not found]`}</Text>
  const path = img.path
  const format = (img.format ?? '').toLowerCase()
  const isSvg = format === 'svg' || /\.svg$/i.test(path)
  try {
    if (isSvg) {
      if (els.Svg === undefined) return <Text dimColor>{`[image: ${alt}]`}</Text>
      const source = await $.fs.read(path, { offset: 0, length: SVG_LIMIT + 1 })
      if (source.length > SVG_LIMIT) return <Text dimColor>{`[image: ${alt}]`}</Text>
      const Svg = els.Svg

      return <Svg source={source} alt={alt} />
    }
    if (els.Image === undefined) return <Text dimColor>{`[image: ${alt}]`}</Text>
    const columns = Math.max(1, Math.min(b.columns, 60, 255))
    const ratio = img.width !== null && img.height !== null && img.width > 0 ? img.height / img.width : 0.5
    const rows = Math.max(1, Math.min(Math.round((columns * ratio) / 2), 24))
    let file = path
    if (format !== 'png') {
      const ran = await $.process.run([b.be.bin, 'thumb', path, '--columns', String(columns)], {
        timeoutMs: 15_000,
      })
      if (ran.exitCode !== 0) return <Text dimColor>{`[image: ${alt}]`}</Text>
      file = ran.stdout.trim()
    }
    const st = await $.fs.stat(file)
    const Image = els.Image

    return (
      <Image
        key={`img:${img.block}:${img.src}`}
        source={{ file, format: 'png', generation: Math.floor(st.mtimeMs) }}
        columns={columns}
        rows={rows}
        alt={alt}
      />
    )
  } catch {
    return <Text dimColor>{`[image: ${alt}]`}</Text>
  }
}

// ---------------------------------------------------------------- outline

export function OutlineList(
  els: Els,
  headings: readonly Heading[],
  onPick: (id: string) => Promise<unknown>,
): RenderElement {
  const { Box, Button, Text } = els
  if (headings.length === 0) return <Text dimColor>No headings.</Text>

  return (
    <Box flexDirection="column">
      {headings.map(head => (
        <Button key={`h:${head.id}`} plain onPress={() => onPick(head.id)}>
          {`${'  '.repeat(Math.max(0, head.level - 1))}${head.text}`}
          {head.total !== undefined && head.total > 0 ? <Text dimColor>{` ${head.done ?? 0}/${head.total}`}</Text> : ''}
        </Button>
      ))}
    </Box>
  )
}

// ---------------------------------------------------------------- tasks

export type Task = { block: string; item: number; done: boolean; text: string }

/**
 * The tasks of the window, from the core's render ops: `["task", checked,
 * item]` followed by the item's text ops `["t", text]`, up to the item's end
 * or a nested list.
 */
export function tasksOf(blocks: readonly WindowBlock[]): Task[] {
  const out: Task[] = []
  for (const block of blocks) {
    if (block.tasks === undefined || block.ops === undefined) continue
    let cur: Task | undefined
    let isOpen = false
    const push = () => {
      if (cur !== undefined) out.push({ ...cur, text: cur.text.trim() })
      cur = undefined
      isOpen = false
    }
    for (const op of block.ops as readonly Op[]) {
      const [kind, a, b] = op
      if (kind === 'task') {
        push()
        cur = { block: block.id, item: Number(b), done: a === true, text: '' }
        isOpen = true
      } else if (!isOpen || cur === undefined) {
        continue
      } else if (kind === 't' && typeof a === 'string') {
        cur.text += a
      } else if (kind === 'sb' || kind === 'br') {
        cur.text += ' '
      } else if ((kind === 's' && a === 'list') || (kind === 'e' && a === 'item')) {
        isOpen = false
      }
    }
    push()
  }

  return out
}

export function TaskList(
  els: Els,
  tasks: readonly Task[],
  onToggle: (t: Task) => Promise<unknown>,
): RenderElement {
  const { Box, Button, Text } = els
  if (tasks.length === 0) return <Text dimColor>No tasks in view.</Text>

  return (
    <Box flexDirection="column">
      {tasks.map(t => (
        <Button
          key={`task:${t.block}:${t.item}`}
          plain
          label={`${t.done ? '☑' : '☐'} ${t.text === '' ? '(untitled task)' : t.text}`}
          onPress={() => onToggle(t)}
        />
      ))}
    </Box>
  )
}

/** All the document's tasks, grouped under their section. */
export function DocTaskList(
  els: Els,
  r: { done: number; total: number; tasks: readonly { block: string; item: number; done: boolean; text: string; heading: string }[] },
  onToggle: (t: { block: string; item: number; done: boolean }) => Promise<unknown>,
): RenderElement {
  const { Box, Button, Text } = els
  if (r.tasks.length === 0) return <Text dimColor>No tasks in this document.</Text>
  const rows: RenderElement[] = [<Text key="sum" dimColor>{`${r.done}/${r.total} done`}</Text>]
  let section: string | undefined
  for (const t of r.tasks) {
    if (t.heading !== section) {
      section = t.heading
      rows.push(<Text key={`sec:${t.block}:${t.item}`} bold>{section === '' ? '(before the first heading)' : section}</Text>)
    }
    rows.push(
      <Button
        key={`task:${t.block}:${t.item}`}
        plain
        label={`${t.done ? '☑' : '☐'} ${t.text === '' ? '(untitled task)' : t.text}`}
        onPress={() => onToggle(t)}
      />,
    )
  }

  return <Box flexDirection="column">{rows}</Box>
}

/** The search view: a field, then each hit's line; pressing one jumps there. */
export function SearchView(
  els: Els,
  s: { query: string; hits: readonly { block: string; offset: number; context: string }[]; more: boolean } | undefined,
  onSubmit: (q: string) => Promise<unknown>,
  onPick: (block: string) => Promise<unknown>,
): RenderElement {
  const { Box, Button, Text, Input } = els
  const field =
    Input === undefined ? (
      <Text dimColor>/lectern find &lt;words&gt; searches this document.</Text>
    ) : (
      <Input key="find" label="Find" placeholder="words in this document" value={s?.query ?? ''} submitLabel="search" autoFocus onSubmit={v => onSubmit(v)} />
    )
  const results =
    s === undefined ? null : s.hits.length === 0 ? (
      <Text dimColor>{`No matches for “${s.query}”.`}</Text>
    ) : (
      <Box flexDirection="column">
        <Text dimColor>{`${s.hits.length}${s.more ? '+' : ''} matches for “${s.query}”`}</Text>
        {s.hits.map((hit, i) => (
          <Button key={`hit:${i}`} plain label={hit.context === '' ? hit.block : hit.context} onPress={() => onPick(hit.block)} />
        ))}
      </Box>
    )

  return (
    <Box flexDirection="column">
      {field}
      {results}
    </Box>
  )
}

// ---------------------------------------------------------------- reports

export function ReportList(
  els: Els,
  reports: readonly Report[],
  now: number,
  age: (now: number, at: number) => string,
  onOpen: (r: Report) => Promise<unknown>,
): RenderElement {
  const { Box, Button, Text } = els
  if (reports.length === 0) return <Text dimColor>No reports yet. An agent's present call lists one here.</Text>

  return (
    <Box flexDirection="column">
      {reports.map(r => (
        <Button key={`report:${r.at}:${r.path}`} plain onPress={() => onOpen(r)}>
          {r.title}
          <Text dimColor>{` · ${basename(r.path)} · ${age(now, r.at)}`}</Text>
        </Button>
      ))}
    </Box>
  )
}
