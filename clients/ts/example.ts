// node clients/ts/example.ts <file.md>: prints the top window, then reprints
// it whenever the file changes. Ctrl-C to stop.
import { Lectern } from "./lectern.ts";

const file = process.argv[2];
if (!file) { console.error("usage: example.ts <file.md>"); process.exit(64); }
const lx = new Lectern();
const hello = await lx.hello();
const doc = await lx.open(file);
console.log(`lectern ${hello.version} · ${doc.title ?? file} · ${doc.blocks} blocks`);
const show = async () => console.log((await lx.window(doc.doc, "top", { after: 20, front_matter: false })).markdown + "\n---");
await show();
if (process.env.LECTERN_EXAMPLE_ONCE) { lx.end(); process.exit(0); }
for await (const cs of lx.changes(doc.doc)) {
  console.log(`changed: v${cs.version} +${cs.inserted.length} ~${cs.changed.length} -${cs.removed.length} · ${cs.progress.done}/${cs.progress.total}`);
  await show();
}
