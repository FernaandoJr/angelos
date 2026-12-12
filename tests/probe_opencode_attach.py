"""Check whether a loopback API prompt appears in an already attached OpenCode TUI."""

import argparse
import base64
from http.server import ThreadingHTTPServer
import json
import os
from pathlib import Path
import pty
import re
import secrets
import select
import subprocess
import tempfile
import termios
from threading import Thread
import time
from urllib.request import Request, urlopen

from probe_acp import profile_environment
from probe_opencode_stream import LocalBackend


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    args = parser.parse_args()
    executable = str(args.executable.resolve(strict=True))
    with (tempfile.TemporaryDirectory(prefix="angelos-opencode-attach-") as temp,
          ThreadingHTTPServer(("127.0.0.1", 0), LocalBackend) as backend):
        root = Path(temp)
        backend.received = []
        worker = Thread(target=backend.serve_forever, daemon=True)
        worker.start()
        password = secrets.token_urlsafe(24)
        model = "fixture/model"
        env = profile_environment(root, {
            "model": model, "enabled_providers": ["fixture"],
            "provider": {"fixture": {
                "npm": "@ai-sdk/openai-compatible",
                "options": {"baseURL": f"http://127.0.0.1:{backend.server_port}/v1",
                            "apiKey": "fixture-key"},
                "models": {"model": {"name": "Fixture"}},
            }},
        }, {"OPENCODE_SERVER_PASSWORD": password, "TERM": "xterm-256color"})
        server = subprocess.Popen([executable, "serve", "--pure", "--hostname", "127.0.0.1"],
                                  cwd=root, env=env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        try:
            if not select.select([server.stdout], [], [], 20)[0]:
                raise RuntimeError("OpenCode server did not announce its address")
            line = server.stdout.readline().decode().strip()
            url = line.rsplit(" ", 1)[-1]
            if not url.startswith("http://127.0.0.1:"):
                raise RuntimeError(f"Invalid loopback server address: {line}")

            def request(path, body):
                auth = base64.b64encode(f"opencode:{password}".encode()).decode()
                with urlopen(Request(url + path, data=json.dumps(body).encode(), headers={
                    "Authorization": f"Basic {auth}", "Content-Type": "application/json",
                }), timeout=20) as response:
                    return response.read()

            session = json.loads(request("/session", {}))["id"]
            master, slave = pty.openpty()
            try:
                termios.tcsetwinsize(slave, (40, 120))
                tui = subprocess.Popen([executable, "attach", url, "--dir", str(root), "--session", session],
                                       cwd=root, env=env, stdin=slave, stdout=slave, stderr=slave)
                try:
                    wait_for(master, b"commands")
                    message_id = "msg_" + secrets.token_hex(12)
                    reply = request(f"/session/{session}/message", {
                        "messageID": message_id,
                        "model": {"providerID": "fixture", "modelID": "model"},
                        "parts": [{"type": "text", "text": "external-terminal-fixture"}],
                    })
                    if b"resposta de teste" not in reply:
                        raise RuntimeError(f"OpenCode returned no fixture reply: {reply[:600]!r}")
                    info = json.loads(reply)["info"]
                    if info["sessionID"] != session or info["parentID"] != message_id:
                        raise RuntimeError("OpenCode did not correlate the reply with the submitted message")
                    wait_for(master, b"resposta de teste")
                    if not backend.received:
                        raise RuntimeError("The model fixture did not receive a prompt")
                    print("The attached OpenCode TUI displayed the external turn's model reply")
                finally:
                    tui.kill()
                    tui.wait(timeout=5)
            finally:
                os.close(slave)
                os.close(master)
        finally:
            server.kill()
            server.wait(timeout=5)
            backend.shutdown()
            worker.join()


def wait_for(terminal, text):
    deadline = time.monotonic() + 20
    output = b""
    while select.select([terminal], [], [], max(0, deadline - time.monotonic()))[0]:
        output = (output + os.read(terminal, 65536))[-65536:]
        if text in re.sub(rb"\x1b\[[0-?]*[ -/]*[@-~]", b"", output):
            return
        if time.monotonic() >= deadline:
            break
    raise RuntimeError(f"Missing {text!r} in terminal output: {output[-800:]!r}")


if __name__ == "__main__":
    main()
