#!/usr/bin/env python3
"""Local control daemon for the WebUI.

Exposes a small HTTP API on 127.0.0.1:8765. It only manages configuration
and process lifecycle of the bridge; the actual SIM logic stays in
core/control and the selected backend. Deliberately bound to loopback.
"""
from __future__ import annotations

import json
import subprocess
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
STATE_FILE = Path(__file__).with_name("state.json")

state = {"frontend": "qti-aidl", "backend": "bridge", "server": "", "running": False}
proc = None


def save() -> None:
    STATE_FILE.write_text(json.dumps(state, ensure_ascii=False, indent=2), encoding="utf-8")


def load() -> None:
    global state
    if STATE_FILE.exists():
        state.update(json.loads(STATE_FILE.read_text(encoding="utf-8")))


class Handler(BaseHTTPRequestHandler):
    def _send(self, payload: dict, code: int = 200) -> None:
        body = json.dumps(payload, ensure_ascii=False).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _body(self) -> dict:
        n = int(self.headers.get("Content-Length", 0))
        return json.loads(self.rfile.read(n) or b"{}")

    def do_GET(self):
        if self.path == "/api/status":
            self._send(state)
        elif self.path == "/api/logs":
            self._send({"logs": []})
        else:
            self._send({"error": "not found"}, 404)

    def do_POST(self):
        global proc
        try:
            data = self._body()
        except ValueError:
            self._send({"error": "invalid json"}, 400)
            return

        if self.path == "/api/config":
            state["frontend"] = data.get("frontend", state["frontend"])
            state["backend"] = data.get("backend", state["backend"])
            save()
            self._send(state)

        elif self.path == "/api/bridge/start":
            if proc and proc.poll() is None:
                self._send({"error": "already running"}, 409)
                return
            state["server"] = data.get("server", state["server"])
            if state["frontend"] == "qti-hidl":
                binary = ROOT / "backends/bridge/client/uimremote_bridge_hidl"
            else:
                binary = ROOT / "products/out/bridge-client-aidl/uimremote_bridge_net"
            if not binary.exists():
                self._send({"error": f"not built: {binary}"}, 400)
                return
            proc = subprocess.Popen([str(binary), "uimRemoteClient0", "0"],
                                    env={**__import__("os").environ,
                                         "BRIDGE_SERVER": state["server"]})
            state["running"] = True
            save()
            self._send(state)

        elif self.path == "/api/bridge/stop":
            if proc and proc.poll() is None:
                proc.terminate()
            proc = None
            state["running"] = False
            save()
            self._send(state)

        else:
            self._send({"error": "not found"}, 404)


if __name__ == "__main__":
    load()
    ThreadingHTTPServer(("127.0.0.1", 8765), Handler).serve_forever()
