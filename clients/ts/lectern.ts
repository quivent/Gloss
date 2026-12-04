// Lectern protocol client for Node >= 22 (no dependencies). Spawns
// `lectern serve --stdio` and speaks JSON-RPC 2.0, one message per line.
import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process";
import { createInterface } from "node:readline";

export type ChangeSet = {
  doc: number; version: number; removed: string[]; inserted: { id: string; after: string | null }[];
  changed: string[]; tail: boolean; focus: string | null; progress: { done: number; total: number }; unseen: number;
};
export type Block = { id: string; kind: string; level?: number; tasks?: [number, number]; changed?: true; bytes: number; ops?: unknown[] };
export type Window = {
  version: number; anchor: string | null; index: number; count: number; blocks: Block[];
  markdown: string; refs: string; has_before: boolean; has_after: boolean; images: unknown[];
};
export type Summary = { doc: number; path: string; version: number; blocks: number; title?: string; status?: string; progress?: { done: number; total: number }; unseen: number };

export class LecternError extends Error {
  code: number;
  kind: string;
  constructor(code: number, message: string, kind: string) {
    super(message);
    this.code = code;
    this.kind = kind;
  }
}

export class Lectern {
  private proc: ChildProcessWithoutNullStreams;
  private next = 1;
  private pending = new Map<number, { ok: (v: any) => void; fail: (e: Error) => void }>();
  private listeners = new Set<(method: string, params: any) => void>();

  constructor(bin = process.env.LECTERN_BIN ?? "lectern") {
    this.proc = spawn(bin, ["serve", "--stdio"], { stdio: ["pipe", "pipe", "inherit"] });
    createInterface({ input: this.proc.stdout }).on("line", (line) => this.onLine(line));
    this.proc.on("exit", () => {
      for (const p of this.pending.values()) p.fail(new Error("lectern exited"));
      this.pending.clear();
    });
  }

  private onLine(line: string) {
    if (!line.trim()) return;
    const msg = JSON.parse(line);
    if (msg.id != null && this.pending.has(msg.id)) {
      const p = this.pending.get(msg.id)!;
      this.pending.delete(msg.id);
      if (msg.error) p.fail(new LecternError(msg.error.code, msg.error.message, msg.error.data?.name ?? ""));
      else p.ok(msg.result);
    } else if (msg.method) {
      for (const l of this.listeners) l(msg.method, msg.params);
    }
  }

  call<T = any>(method: string, params: object = {}): Promise<T> {
    const id = this.next++;
    return new Promise((ok, fail) => {
      this.pending.set(id, { ok, fail });
      this.proc.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
    });
  }

  hello() { return this.call<{ protocol: number; version: string; features: string[] }>("hello", { client: "ts" }); }
  open(path: string) { return this.call<Summary>("open", { path }); }
  window(doc: number, anchor = "top", opts: { before?: number; after?: number; max_bytes?: number; ops?: boolean; front_matter?: boolean } = {}) {
    return this.call<Window>("window", { doc, anchor, ...opts });
  }
  close(doc: number) { return this.call<boolean>("close", { doc }); }

  /** Subscribes to a document; `fn` receives each ChangeSet. Returns an unsubscribe function. */
  async subscribe(doc: number, fn: (cs: ChangeSet) => void): Promise<() => void> {
    const l = (method: string, params: any) => { if (method === "changed" && params.doc === doc) fn(params); };
    this.listeners.add(l);
    await this.call("subscribe", { doc });
    return () => { this.listeners.delete(l); void this.call("unsubscribe", { doc }); };
  }

  /** The ChangeSets of a document as an async iterator. */
  async *changes(doc: number): AsyncGenerator<ChangeSet> {
    const queue: ChangeSet[] = [];
    let wake: (() => void) | null = null;
    const stop = await this.subscribe(doc, (cs) => { queue.push(cs); wake?.(); });
    try {
      for (;;) {
        while (queue.length) yield queue.shift()!;
        await new Promise<void>((r) => (wake = r));
        wake = null;
      }
    } finally { stop(); }
  }

  end() { this.proc.stdin.end(); }
}
