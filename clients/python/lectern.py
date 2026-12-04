"""Lectern protocol client (Python 3.11+, stdlib only).

Spawns `lectern serve --stdio` and speaks JSON-RPC 2.0, one message per line.
"""
from __future__ import annotations

import itertools
import json
import os
import queue
import subprocess
import threading
from typing import Any, Callable, Iterator


class LecternError(Exception):
    def __init__(self, code: int, message: str, name: str = ""):
        super().__init__(message)
        self.code, self.name = code, name


class Lectern:
    def __init__(self, bin: str | None = None):
        self._proc = subprocess.Popen(
            [bin or os.environ.get("LECTERN_BIN", "lectern"), "serve", "--stdio"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1,
        )
        self._ids = itertools.count(1)
        self._lock = threading.Lock()
        self._pending: dict[int, queue.Queue] = {}
        self._listeners: list[Callable[[str, dict], None]] = []
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self) -> None:
        for line in self._proc.stdout:  # type: ignore[union-attr]
            if not line.strip():
                continue
            msg = json.loads(line)
            if msg.get("id") is not None and msg["id"] in self._pending:
                self._pending.pop(msg["id"]).put(msg)
            elif "method" in msg:
                for fn in list(self._listeners):
                    fn(msg["method"], msg.get("params", {}))
        for q in self._pending.values():
            q.put({"error": {"code": -1, "message": "lectern exited"}})

    def call(self, method: str, **params: Any) -> Any:
        i = next(self._ids)
        q: queue.Queue = queue.Queue(maxsize=1)
        self._pending[i] = q
        with self._lock:
            self._proc.stdin.write(json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params}) + "\n")  # type: ignore[union-attr]
            self._proc.stdin.flush()  # type: ignore[union-attr]
        msg = q.get()
        if "error" in msg:
            e = msg["error"]
            raise LecternError(e["code"], e["message"], e.get("data", {}).get("name", ""))
        return msg["result"]

    def hello(self) -> dict:
        return self.call("hello", client="python")

    def open(self, path: str) -> dict:
        return self.call("open", path=os.path.abspath(path))

    def window(self, doc: int, anchor: str = "top", **opts: Any) -> dict:
        return self.call("window", doc=doc, anchor=anchor, **opts)

    def close(self, doc: int) -> bool:
        return self.call("close", doc=doc)

    def subscribe(self, doc: int, fn: Callable[[dict], None]) -> Callable[[], None]:
        """Calls fn with each ChangeSet of doc; returns an unsubscribe function."""
        def listener(method: str, params: dict) -> None:
            if method == "changed" and params.get("doc") == doc:
                fn(params)
        self._listeners.append(listener)
        self.call("subscribe", doc=doc)

        def stop() -> None:
            self._listeners.remove(listener)
            self.call("unsubscribe", doc=doc)
        return stop

    def changes(self, doc: int) -> Iterator[dict]:
        """The ChangeSets of doc, as they come."""
        q: queue.Queue = queue.Queue()
        stop = self.subscribe(doc, q.put)
        try:
            while True:
                yield q.get()
        finally:
            stop()

    def end(self) -> None:
        if self._proc.stdin:
            self._proc.stdin.close()
        self._proc.wait(timeout=5)
