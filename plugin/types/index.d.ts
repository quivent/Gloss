// The lectern plugin's $.state contract (SPECIFICATION §5.2).
// Document text is never stored here: only where the pane stands.

export type Doc = {
  path: string
  doc: number
  version: number
  anchor: string
  title?: string
  status?: string
  owner?: string
  updated?: string
  progress?: [number, number]
  changed: number
  /** Blocks removed since everything was last marked seen (a deletion leaves a trace). */
  removed?: number
  /** Folded headings (block ids); the pane skips their sections. */
  folds?: string[]
  deleted?: true
}

export type Report = { path: string; title: string; at: number }

export type View = 'doc' | 'outline' | 'tasks' | 'reports' | 'search'

declare module 'claude-code' {
  interface PluginState {
    lectern: {
      doc: Shaped<Doc | null>
      follow: Shaped<boolean>
      view: Shaped<View>
      reports: Shaped<Report[]>
    }
  }
}
