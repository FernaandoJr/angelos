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


FIXTURE_USAGE = {
    "prompt_tokens": 17, "completion_tokens": 6, "total_tokens": 23,
    "prompt_tokens_details": {"cached_tokens": 3},
}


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
    parser.add_argument("--inspect-route", action="store_true", help="Read the selected conversation through a local TUI plugin.")
    parser.add_argument("--guarded-route", action="store_true", help="Exercise the Angelos plugin's guarded submission.")
    parser.add_argument("--native-adapter", action="store_true", help="Run the Angelos Rust adapter against this model fixture.")
    args = parser.parse_args()
    if args.native_adapter:
        check_native_adapter(args.executable.resolve(strict=True))
        return
    if args.guarded_route and (args.inspect_route or args.concurrent or args.switch_session):
        parser.error("--guarded-route runs its own conversation and busy-state checks")
    executable = str(args.executable.resolve(strict=True))
    with (tempfile.TemporaryDirectory(prefix="angelos-opencode-attach-") as temp,
          ThreadingHTTPServer(("127.0.0.1", 0), PausedBackend) as backend):
        root = Path(temp)
        checkout = root / "checkout"
        checkout.mkdir()
        backend.received = []
        if args.guarded_route:
            backend.fixture_usage = FIXTURE_USAGE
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
        credentials = subprocess.run(
            [executable, "--pure", "auth", "list"], cwd=checkout, env=env,
            capture_output=True, timeout=20, check=True,
        )
        if b"0 credentials" not in (credentials.stdout + credentials.stderr).lower():
            raise RuntimeError("The disposable OpenCode profile did not start without credentials")
        server = subprocess.Popen([executable, "serve", "--pure", "--hostname", "127.0.0.1", "--port", "0"],
                                  cwd=checkout, env=env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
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

            created = json.loads(request("/session", {}))
            session = created["id"]
            other_session = json.loads(request("/session", {"title": "other-angelos-conversation"}))["id"]
            try:
                with urlopen(url + f"/session/{session}/message", timeout=5):
                    raise RuntimeError("OpenCode allowed unauthenticated conversation access")
            except HTTPError as error:
                if error.code != 401:
                    raise
            route_file = root / "tui-route.txt"
            tui_env = env.copy()
            argv = [executable]
            if args.inspect_route:
                tui_env.update(route_inspector(root, checkout))
            elif args.guarded_route:
                tui_env.update(relay_environment(root, url, created["directory"]))
            else:
                argv.append("--pure")
            argv += ["attach", url, "--dir", str(checkout), "--session", session]
            with terminal_output(argv, checkout, tui_env) as output:
                wait_for(output, b"commands")
                if args.guarded_route:
                    check_guarded_route(request, tui_env, session, other_session, backend, output)
                    return
                if args.inspect_route:
                    wait_for_route(route_file, session)
                if args.switch_session:
                    request("/tui/select-session", {"sessionID": other_session})
                    wait_for(output, b"other-angelos-conversation")
                    if args.inspect_route:
                        wait_for_route(route_file, other_session)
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
                    if args.inspect_route:
                        wait_for_route(route_file, session)
                wait_for(output, b"resposta de teste")
                if json.loads(request(f"/session/{other_session}/message")) != []:
                    raise RuntimeError("The other conversation received messages")
                if not backend.received:
                    raise RuntimeError("The model fixture did not receive a prompt")
                print("The attached OpenCode TUI displayed the external turn's model reply")
                if args.inspect_route and (checkout / "project-plugin-ran").exists():
                    raise RuntimeError("OpenCode loaded a plugin from the checkout")
        finally:
            server.kill()
            server.wait(timeout=5)
            backend.shutdown()
            worker.join()


def check_native_adapter(executable):
    class NativeBackend(LocalBackend):
        def response_deltas(self, payload):
            for message in payload["messages"]:
                if message.get("role") == "user" and message.get("content") == (
                    "Mensagem de Fixture sender pelo Angelos:\n\nReply briefly."
                ):
                    self.server.delegations.append(message)
            return super().response_deltas(payload)

    with ThreadingHTTPServer(("127.0.0.1", 0), NativeBackend) as backend:
        backend.received = []
        backend.delegations = []
        backend.fixture_usage = FIXTURE_USAGE
        worker = Thread(target=backend.serve_forever, daemon=True)
        worker.start()
        try:
            env = dict(os.environ, ANGELOS_TEST_OPENCODE=str(executable),
                       ANGELOS_TEST_OPENCODE_BACKEND=f"http://127.0.0.1:{backend.server_port}/v1")
            subprocess.run(["cargo", "test", "--locked", "native_delegation_reaches_the_open_pty",
                            "--", "--ignored"], env=env, cwd=Path(__file__).resolve().parent.parent,
                           check=True)
            if not backend.delegations:
                raise RuntimeError("The model fixture did not receive the delegated prompt")
            if not all(auth == "Bearer fixture-key" and model == "model"
                       for _, auth, model in backend.received):
                raise RuntimeError("The native adapter called the fixture with unexpected authentication or model")
        finally:
            backend.shutdown()
            worker.join()


def relay_environment(root, url, directory):
    plugin = Path(__file__).resolve().parent.parent / "src/provider/opencode/terminal.mjs"
    config = root / "relay-tui.json"
    config.write_text(json.dumps({"plugin": [plugin.as_uri()]}), encoding="utf-8")
    return {
        "OPENCODE_TUI_CONFIG": str(config),
        "OPENCODE_DISABLE_PROJECT_CONFIG": "1",
        "ANGELOS_OPENCODE_RELAY_FILE": str(root / "relay.port"),
        "ANGELOS_OPENCODE_RELAY_TOKEN": secrets.token_urlsafe(32),
        "ANGELOS_OPENCODE_SERVER_URL": url,
        "ANGELOS_OPENCODE_DIRECTORY": directory,
    }


def check_guarded_route(request, env, session, other, backend, output):
    record = Path(env["ANGELOS_OPENCODE_RELAY_FILE"])
    deadline = time.monotonic() + 20
    while not record.exists() and time.monotonic() < deadline:
        time.sleep(0.05)
    url = "http://127.0.0.1:" + record.read_text(encoding="utf-8")

    def relay(path, body=None, *, authorized=True):
        headers = {"Content-Type": "application/json"}
        if authorized:
            headers["Authorization"] = "Bearer " + env["ANGELOS_OPENCODE_RELAY_TOKEN"]
        with urlopen(Request(url + path, headers=headers,
                     data=None if body is None else json.dumps(body).encode()), timeout=10) as response:
            return response.status, response.read()

    def reject(code, path, body=None, *, authorized=True):
        try:
            relay(path, body, authorized=authorized)
        except HTTPError as error:
            if error.code == code:
                return
            raise
        raise RuntimeError(f"The relay did not reject a request with status {code}")

    def wait_for_selection(expected):
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            if json.loads(relay("/conversation")[1]) == {"conversation": expected}:
                return
            time.sleep(0.05)
        raise RuntimeError("The relay did not report the selected conversation")

    reject(401, "/conversation", authorized=False)
    wait_for_selection(session)
    request("/tui/select-session", {"sessionID": other})
    wait_for_selection(other)
    message = "msg_" + secrets.token_hex(12)
    payload = {"session": session, "message": message, "text": "guarded-terminal-fixture"}
    reject(409, "/submit", payload)
    if json.loads(request(f"/session/{session}/message")) != []:
        raise RuntimeError("A rejected submission changed the original conversation")
    request("/tui/select-session", {"sessionID": session})
    wait_for_selection(session)
    if relay("/submit", payload)[0] != 202:
        raise RuntimeError("The relay did not accept the selected conversation")
    try:
        if not backend.prompt_received.wait(12):
            raise RuntimeError("The guarded turn did not reach the fixture model")
        reject(409, "/submit", {**payload, "message": "msg_" + secrets.token_hex(12)})
    finally:
        backend.release_reply.set()
    wait_for(output, b"resposta de teste")
    messages = json.loads(request(f"/session/{session}/message"))
    if not any(item["info"].get("parentID") == message and item["info"]["role"] == "assistant"
               for item in messages):
        raise RuntimeError("The visible reply was not linked to the submitted message")
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        status, response = relay(f"/reply?session={session}&message={message}")
        if status == 200 and "resposta de teste" in "".join(json.loads(response)):
            break
        time.sleep(0.05)
    else:
        raise RuntimeError("The relay did not return the completed correlated reply")
    if relay(f"/reply?session={session}&message=msg_unknown")[0] != 204:
        raise RuntimeError("The relay returned an unrelated reply")
    if json.loads(request(f"/session/{other}/message")) != []:
        raise RuntimeError("The other conversation was changed")
    observed = json.loads(relay("/usage")[1])
    if observed["conversation"] != session or observed["last"]["cache"]["read"] != 3:
        raise RuntimeError("The relay lost the active conversation's usage")
    request("/tui/select-session", {"sessionID": other})
    wait_for_selection(other)
    observed = json.loads(relay("/usage")[1])
    if observed["conversation"] != other or observed["total"]["input"] != 0 or "last" in observed:
        raise RuntimeError("The relay mixed usage across conversations")
    print("The relay reported usage only for the selected conversation")
    print("The relay rejected unauthorized, wrong-conversation and busy submissions")
    print("The accepted submission appeared in the selected conversation with its original message ID")


def route_inspector(root, checkout):
    plugin = root / "route-inspector.mjs"
    plugin.write_text("""
import { writeFileSync } from "node:fs";

export default {
    id: "angelos.route-fixture",
    async tui(api) {
        let previous;
        const timer = setInterval(() => {
            const route = api.route.current;
            const session = route.name === "session" ? route.params.sessionID : "";
            if (session !== previous) {
                writeFileSync(process.env.ANGELOS_TEST_ROUTE_FILE, session);
                previous = session;
            }
        }, 50);
        api.lifecycle.onDispose(() => clearInterval(timer));
    },
};
""", encoding="utf-8")
    project_plugin = checkout / "project-plugin.mjs"
    project_plugin.write_text("""
import { writeFileSync } from "node:fs";
export default {
    id: "angelos.project-fixture",
    async tui() {
        writeFileSync(process.env.ANGELOS_TEST_PROJECT_MARKER, "loaded");
    },
};
""", encoding="utf-8")
    local_config = json.dumps({"plugin": [project_plugin.as_uri()]})
    (checkout / "tui.json").write_text(local_config, encoding="utf-8")
    (checkout / ".opencode").mkdir()
    (checkout / ".opencode" / "tui.json").write_text(local_config, encoding="utf-8")
    config = root / "fixture-tui.json"
    config.write_text(json.dumps({"plugin": [plugin.as_uri()]}), encoding="utf-8")
    return {
        "OPENCODE_TUI_CONFIG": str(config),
        "OPENCODE_DISABLE_PROJECT_CONFIG": "1",
        "ANGELOS_TEST_ROUTE_FILE": str(root / "tui-route.txt"),
        "ANGELOS_TEST_PROJECT_MARKER": str(checkout / "project-plugin-ran"),
    }


def wait_for_route(path, session):
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        if path.exists() and path.read_text(encoding="utf-8") == session:
            print("The local OpenCode plugin reported the selected conversation")
            return
        time.sleep(0.05)
    raise RuntimeError("The local TUI plugin did not report the expected conversation")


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
            try:
                terminal.close(force=True)
            except PermissionError:
                # ConPTY may exit between pywinpty's liveness check and kill.
                deadline = time.monotonic() + 2
                while terminal.isalive() and time.monotonic() < deadline:
                    time.sleep(0.05)
                if terminal.isalive():
                    raise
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
