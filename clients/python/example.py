"""python3 clients/python/example.py <file.md>: prints the top window, then
reprints it whenever the file changes. Ctrl-C to stop."""
import functools
import os
import sys

print = functools.partial(print, flush=True)  # noqa: A001 (live output)

sys.path.insert(0, os.path.dirname(__file__))
from lectern import Lectern  # noqa: E402

if len(sys.argv) < 2:
    sys.exit("usage: example.py <file.md>")
lx = Lectern()
hello = lx.hello()
doc = lx.open(sys.argv[1])
print(f"lectern {hello['version']} · {doc.get('title', sys.argv[1])} · {doc['blocks']} blocks")
show = lambda: print(lx.window(doc["doc"], "top", after=20, front_matter=False)["markdown"] + "\n---")  # noqa: E731
show()
if os.environ.get("LECTERN_EXAMPLE_ONCE"):
    lx.end()
    sys.exit(0)
for cs in lx.changes(doc["doc"]):
    print(f"changed: v{cs['version']} +{len(cs['inserted'])} ~{len(cs['changed'])} -{len(cs['removed'])} · {cs['progress']['done']}/{cs['progress']['total']}")
    show()
