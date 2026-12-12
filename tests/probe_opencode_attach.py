"""Check whether a loopback API prompt appears in an already attached OpenCode TUI."""

import argparse
import base64
from http.server import ThreadingHTTPServer
import json
import os
from pathlib import Path
from contextlib import contextmanager
from queue import Empty, Queue
import re
import secrets
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from threading import Event, Thread
import time
from urllib.request import Request, urlopen
from urllib.error import HTTPError

from probe_acp import profile_environment
from probe_opencode_stream import LocalBackend


class PausedBackend(LocalBackend):
    def response_deltas(self, payload):
        self.server.prompt_received.set()
        if not self.server.release_reply.wait(15):
            raise RuntimeError("Timeout waiting for the status check")
        return super().response_deltas(payload)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--concurrent", action="store_true", help="Submit a second prompt during the first turn.")
    parser.add_argument("--switch-session", action="store_true", help="Change the attached TUI route before submitting.")
    args = parser.parse_args()
    executable = str(args.executable.resolve(strict=True))
    with (tempfile.TemporaryDirectory(prefix="angelos-opencode-attach-") as temp,
          ThreadingHTTPServer(("127.0.0.1", 0), PausedBackend) as backend):
        root = Path(temp)
        backend.received = []
        backend.prompt_received = Event()
        backend.release_reply = Event()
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
        server = subprocess.Popen([executable, "serve", "--pure", "--hostname", "127.0.0.1", "--port", "0"],
                                  cwd=root, env=env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        try:
            startup = Queue()
            Thread(target=lambda: startup.put(server.stdout.readline()), daemon=True).start()
            try:
                line = startup.get(timeout=20).decode().strip()
            except Empty as error:
                raise RuntimeError("OpenCode server did not announce its address") from error
            url = line.rsplit(" ", 1)[-1]
            if not url.startswith("http://127.0.0.1:"):
                raise RuntimeError(f"Invalid loopback server address: {line}")

            def request(path, body=None):
                auth = base64.b64encode(f"opencode:{password}".encode()).decode()
                data = json.dumps(body).encode() if body is not None else None
                with urlopen(Request(url + path, data=data, headers={
                    "Authorization": f"Basic {auth}", "Content-Type": "application/json",
                }), timeout=20) as response:
                    return response.read()

            session = json.loads(request("/session", {}))["id"]
            other_session = json.loads(request("/session", {"title": "other-angelos-conversation"}))["id"]
            try:
                with urlopen(url + f"/session/{session}/message", timeout=5):
                    raise RuntimeError("OpenCode allowed unauthenticated conversation access")
            except HTTPError as error:
                if error.code != 401:
                    raise
            argv = [executable, "--pure", "attach", url, "--dir", str(root), "--session", session]
            with terminal_output(argv, root, env) as output:
                wait_for(output, b"commands")
                if args.switch_session:
                    request("/tui/select-session", {"sessionID": other_session})
                    wait_for(output, b"other-angelos-conversation")
                    print("The attached terminal changed conversations after startup")
                message_id = "msg_" + secrets.token_hex(12)
                payload = {
                    "messageID": message_id,
                    "model": {"providerID": "fixture", "modelID": "model"},
                    "parts": [{"type": "text", "text": "external-terminal-fixture"}],
                }
                second_id = "msg_" + secrets.token_hex(12)
                second_payload = {**payload, "messageID": second_id,
                                  "parts": [{"type": "text", "text": "second-terminal-fixture"}]}
                with ThreadPoolExecutor(max_workers=1) as pool:
                    pending = pool.submit(request, f"/session/{session}/message", payload)
                    try:
                        if not backend.prompt_received.wait(12):
                            raise RuntimeError("OpenCode did not call the fixture model")
                        status = json.loads(request("/session/status"))
                        if status.get(session, {}).get("type") != "busy":
                            raise RuntimeError(f"Expected busy status for the active session: {status}")
                        if args.concurrent:
                            request(f"/session/{session}/prompt_async", second_payload)
                    finally:
                        backend.release_reply.set()
                    reply = pending.result()
                if b"resposta de teste" not in reply:
                    raise RuntimeError(f"OpenCode returned no fixture reply: {reply[:600]!r}")
                info = json.loads(reply)["info"]
                if info["sessionID"] != session:
                    raise RuntimeError("OpenCode returned a reply for the wrong session")
                if args.concurrent and info["parentID"] == second_id:
                    print("The first HTTP request returned a reply parented to the second prompt")
                elif info["parentID"] != message_id:
                    raise RuntimeError("OpenCode did not correlate the reply with the submitted message")
                if args.concurrent:
                    messages = json.loads(request(f"/session/{session}/message"))
                    for prompt_id in (message_id, second_id):
                        replies = [item for item in messages
                                   if item["info"].get("parentID") == prompt_id
                                   and item["info"].get("sessionID") == session
                                   and item["info"].get("role") == "assistant"]
                        text = "".join(part.get("text", "") for item in replies for part in item["parts"])
                        if "resposta de teste" not in text:
                            raise RuntimeError(f"Missing fixture reply in history for {prompt_id}")
                    print("Both replies were recoverable from session history by their parent IDs")
                if args.switch_session:
                    if wait_for(output, b"resposta de teste", timeout=2, required=False):
                        raise RuntimeError("The reply appeared while another conversation was selected")
                    print("The reply stayed in its original conversation after the terminal switched")
                    request("/tui/select-session", {"sessionID": session})
                wait_for(output, b"resposta de teste")
                if json.loads(request(f"/session/{other_session}/message")) != []:
                    raise RuntimeError("The other conversation received messages")
                if not backend.received:
                    raise RuntimeError("The model fixture did not receive a prompt")
                print("The attached OpenCode TUI displayed the external turn's model reply")
        finally:
            server.kill()
            server.wait(timeout=5)
            backend.shutdown()
            worker.join()


def read_terminal(read, output):
    try:
        while chunk := read():
            output.put(chunk)
    except (EOFError, OSError):
        pass
    finally:
        output.put(b"")


@contextmanager
def terminal_output(argv, cwd, env):
    output = Queue()
    if os.name == "nt":
        from winpty import PtyProcess

        terminal = PtyProcess.spawn(argv, cwd=str(cwd), env=env, dimensions=(40, 120))
        Thread(target=read_terminal, args=(lambda: terminal.read().encode(), output), daemon=True).start()
        try:
            yield output
        finally:
            terminal.close(force=True)
    else:
        import pty
        import termios

        master, slave = pty.openpty()
        try:
            termios.tcsetwinsize(slave, (40, 120))
            with subprocess.Popen(argv, cwd=cwd, env=env, stdin=slave, stdout=slave, stderr=slave) as terminal:
                Thread(target=read_terminal, args=(lambda: os.read(master, 65536), output), daemon=True).start()
                try:
                    yield output
                finally:
                    terminal.kill()
                    terminal.wait(timeout=5)
        finally:
            os.close(slave)
            os.close(master)


def wait_for(chunks, text, *, timeout=20, required=True):
    deadline = time.monotonic() + timeout
    output = b""
    while (remaining := deadline - time.monotonic()) > 0:
        try:
            chunk = chunks.get(timeout=remaining)
        except Empty:
            break
        if not chunk:
            break
        output = (output + chunk)[-65536:]
        if text in re.sub(rb"\x1b\[[0-?]*[ -/]*[@-~]", b"", output):
            return True
    if required:
        raise RuntimeError(f"Missing {text!r} in terminal output: {output[-800:]!r}")
    return False


if __name__ == "__main__":
    main()
