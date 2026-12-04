"""Liveness (PURPOSE metric 4): how reliably and how fast the daemon tells a
subscriber about writes made outside Claude Code (editors, scripts, other
sessions). Appends and in-place rewrites, timed from write to notification.

python3 bench/tools/liveness.py [count]   (uses target/release/lectern, a private socket)
"""
import json, os, subprocess, sys, tempfile, threading, time, queue

root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
bin_ = os.path.join(root, "target/release/lectern")
count = int(sys.argv[1]) if len(sys.argv) > 1 else 300
tmp = tempfile.mkdtemp(prefix="lectern-live-")
env = dict(os.environ, LECTERN_SOCKET_DIR=os.path.join(tmp, "s"), LECTERN_SEEN_DIR=os.path.join(tmp, "seen"))
doc = os.path.join(tmp, "doc.md")
text = "# Live\n\nfirst\n"
open(doc, "w").write(text)

sub = subprocess.Popen([bin_, "subscribe", "--client", "live"], stdout=subprocess.PIPE, text=True, env=env)
q = queue.Queue()
threading.Thread(target=lambda: [q.put((time.perf_counter(), json.loads(l))) for l in sub.stdout if l.strip()], daemon=True).start()
time.sleep(0.3)
rpc = lambda m, p: json.loads(subprocess.run([bin_, "rpc", "--client", "live", m, json.dumps(p)], capture_output=True, text=True, env=env).stdout)
n = rpc("open", {"path": doc})["doc"]
rpc("subscribe", {"doc": n})
while not q.empty():
    q.get()

lat, missed = [], 0
for i in range(count):
    if i % 2 == 0:
        text += f"\nappended paragraph {i}\n"
        t0 = time.perf_counter()
        with open(doc, "a") as f:
            f.write(f"\nappended paragraph {i}\n")
    else:
        text = text.replace("first", f"first (rewrite {i})", 1) if "first" in text else text + "x"
        t0 = time.perf_counter()
        with open(doc + ".tmp", "w") as f:
            f.write(text)
        os.replace(doc + ".tmp", doc)  # an atomic save, as editors do
    got = None
    deadline = t0 + 2.0
    while time.perf_counter() < deadline:
        try:
            ts, msg = q.get(timeout=max(0.0, deadline - time.perf_counter()))
        except queue.Empty:
            break
        if msg.get("method") == "changed":
            got = ts
            break
    if got is None:
        missed += 1
    else:
        lat.append((got - t0) * 1000)
    time.sleep(0.05)

sub.kill()
lat.sort()
pct = lambda p: round(lat[min(len(lat) - 1, int(len(lat) * p))], 1) if lat else None
print(json.dumps({"writes": count, "notified": len(lat), "missed": missed, "delivered_pct": round(100 * len(lat) / count, 2),
                  "p50_ms": pct(0.5), "p95_ms": pct(0.95), "p99_ms": pct(0.99), "max_ms": round(max(lat), 1) if lat else None}))
