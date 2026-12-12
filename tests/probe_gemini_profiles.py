"""Verify Gemini CLI profile routing and resume with a loopback Gemini fixture."""

import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import subprocess
import tempfile
from threading import Thread
from uuid import uuid4

from probe_acp import profile_environment


class GeminiBackend(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        key = self.headers.get("x-goog-api-key")
        self.server.received.append((self.path, key, payload["contents"]))
        parts = [{"text": "gemini fixture answer"}]
        if self.server.mcp_profile:
            responses = [part["functionResponse"] for message in payload["contents"]
                         for part in message.get("parts", []) if "functionResponse" in part]
            if responses:
                self.server.mcp_result = any(
                    self.server.mcp_profile in json.dumps(item) and "is_self" in json.dumps(item)
                    for item in responses
                )
            else:
                names = [declaration["name"] for tool in payload.get("tools", [])
                         for declaration in tool.get("functionDeclarations", [])]
                name = next((name for name in names if name.endswith("get_usage")), None)
                if name:
                    parts = [{"functionCall": {"name": name, "args": {"scope": "self", "refresh": False}}}]
        packet = {"candidates": [{"content": {
            "role": "model", "parts": parts,
        }, "finishReason": "STOP"}],
            "usageMetadata": {"promptTokenCount": 2, "candidatesTokenCount": 3, "totalTokenCount": 5}}
        body = f"data: {json.dumps(packet)}\n\n".encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("node", type=Path)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--angelos", type=Path)
    parser.add_argument("--verify-lifecycle", action="store_true",
                        help="Check native session hook identity and persisted token records.")
    args = parser.parse_args()
    command = [str(path.resolve(strict=True)) for path in (args.node, args.cli)]
    with (tempfile.TemporaryDirectory(prefix="angelos-gemini-") as temp,
          ThreadingHTTPServer(("127.0.0.1", 0), GeminiBackend) as server):
        root = Path(temp).resolve()
        checkout = root / "checkout with spaces"
        checkout.mkdir()
        server.received = []
        server.mcp_profile = None
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            profiles = {}
            accounts = root / ("Angelos" if os.name == "nt" else "angelos") / "accounts"
            accounts.mkdir(parents=True)
            for label in ("profile-a", "profile-b"):
                profile = accounts / label
                profile.mkdir()
                settings = profile / ".gemini"
                settings.mkdir()
                config = {"security": {"auth": {"selectedType": "gemini-api-key"}}}
                hook_env = {}
                if args.verify_lifecycle:
                    hook_env = configure_lifecycle(config, profile, checkout, command[0], args.angelos)
                (settings / "settings.json").write_text(json.dumps(config), encoding="utf-8")
                key = f"fixture-key-{label}"
                session = str(uuid4())
                env = profile_environment(profile, environment={
                    "GEMINI_CLI_HOME": str(profile),
                    "GOOGLE_GEMINI_BASE_URL": f"http://127.0.0.1:{server.server_port}",
                    "GEMINI_API_KEY": key,
                    "GEMINI_TELEMETRY_ENABLED": "false",
                    **hook_env,
                })
                profiles[label] = (session, env, key)
                check_turn(server, command, checkout, env, key, ["--session-id", session], label)
            for label, (session, env, key) in profiles.items():
                check_turn(server, command, checkout, env, key, ["--resume", session], label + "-resume",
                           prior_prompt=label)
                if args.verify_lifecycle:
                    verify_lifecycle(Path(env["GEMINI_CLI_HOME"]), checkout, session)
                    if args.angelos:
                        check_angelos_usage(args.angelos, root, Path(env["GEMINI_CLI_HOME"]),
                                            Path(env["ANGELOS_GEMINI_RUNTIME"]), session)
                foreign = next(value[0] for value in profiles.values() if value[0] != session)
                server.received.clear()
                result = run(command, checkout, env, ["--resume", foreign], "foreign-session")
                if result.returncode == 0 or server.received:
                    raise RuntimeError("Gemini did not reject the foreign session before calling the model")
            print("Gemini CLI resumed both profiles with their original history and rejected foreign IDs")
            if args.verify_lifecycle:
                print("Each profile reported its exact startup and resume IDs and its own persisted token records")
            if args.angelos:
                for label, (_, env, key) in profiles.items():
                    profile = accounts / label
                    (profile / "account.json").write_text(json.dumps({
                        "name": label, "home": str(profile), "provider": "gemini-cli",
                    }), encoding="utf-8")
                    settings = profile / ".gemini" / "settings.json"
                    config = json.loads(settings.read_text(encoding="utf-8"))
                    platform_key = "LOCALAPPDATA" if os.name == "nt" else "XDG_DATA_HOME"
                    config["mcpServers"] = {"angelos": {
                        "command": str(args.angelos.resolve(strict=True)), "args": ["agent", "serve"],
                        "env": {"ANGELOS_AGENT": str(profile), platform_key: str(root)},
                        "includeTools": ["get_usage"], "trust": True, "timeout": 120_000,
                    }}
                    settings.write_text(json.dumps(config), encoding="utf-8")
                    server.mcp_profile = label
                    server.mcp_result = False
                    check_turn(server, command, checkout, env, key, ["--session-id", str(uuid4())], "MCP fixture")
                    if not server.mcp_result:
                        raise RuntimeError(f"Gemini did not receive MCP usage for {label}")
                print("Gemini called the Angelos MCP and identified both calling profiles")
            server.mcp_profile = None
            workspace_key = "fixture-workspace-override"
            config_dir = checkout / ".gemini"
            config_dir.mkdir()
            (config_dir / ".env").write_text(f"GEMINI_API_KEY={workspace_key}\n", encoding="utf-8")
            for label, (_, env, key) in profiles.items():
                home = Path(env["GEMINI_CLI_HOME"])
                (home / ".gemini" / ".env").write_text(f"GEMINI_API_KEY={key}\n", encoding="utf-8")
                saved_env = {name: value for name, value in env.items() if name != "GEMINI_API_KEY"}
                server.received.clear()
                result = run(command, checkout, saved_env, ["--session-id", str(uuid4())], "workspace auth probe")
                if result.returncode or "gemini fixture answer" not in result.stdout:
                    raise RuntimeError(f"Gemini workspace auth probe failed: {result.stderr}\n{result.stdout}")
                keys = {header for _, header, _ in server.received}
                if keys not in ({key}, {workspace_key}):
                    raise RuntimeError("Gemini selected an unexpected credential")
                print(f"{label}: Gemini used the workspace credential: {workspace_key in keys}")
        finally:
            server.shutdown()
            worker.join()


def configure_lifecycle(config, profile, checkout, node, angelos):
    observer = profile / "observe lifecycle.cjs"
    observer.write_text(r"""
const fs = require("node:fs");
const { session_id, transcript_path, cwd, source } = JSON.parse(fs.readFileSync(0, "utf8"));
fs.appendFileSync(process.env.ANGELOS_FIXTURE_LIFECYCLE,
    JSON.stringify({ session_id, transcript_path, cwd, source }) + "\n");
process.stdout.write("{}");
""", encoding="utf-8")
    command = ('& $env:ANGELOS_FIXTURE_NODE $env:ANGELOS_FIXTURE_HOOK'
               if os.name == "nt" else '"$ANGELOS_FIXTURE_NODE" "$ANGELOS_FIXTURE_HOOK"')
    hook_env = {
        "ANGELOS_FIXTURE_HOOK": str(observer),
        "ANGELOS_FIXTURE_NODE": node,
        "ANGELOS_FIXTURE_LIFECYCLE": str(profile / "lifecycle.jsonl"),
    }
    config["hooksConfig"] = {"enabled": True}
    config["hooks"] = {"SessionStart": [{"hooks": [{
        "name": "angelos-session-fixture", "type": "command", "command": command, "env": hook_env,
    }]}]}
    if angelos:
        runtime = profile / "angelos fixture runtime"
        runtime.mkdir()
        (runtime / "checkout.json").write_text(json.dumps(str(checkout)), encoding="utf-8")
        hook_env.update(ANGELOS_GEMINI_RUNTIME=str(runtime),
                        ANGELOS_GEMINI_EXECUTABLE=str(angelos.resolve(strict=True)))
        callback = ('if ($env:ANGELOS_GEMINI_RUNTIME) { & $env:ANGELOS_GEMINI_EXECUTABLE agent hook gemini-cli }'
                    if os.name == "nt" else
                    'if [ -n "${ANGELOS_GEMINI_RUNTIME:-}" ]; then "$ANGELOS_GEMINI_EXECUTABLE" agent hook gemini-cli; fi')
        hook = {"name": "angelos-session-observer", "type": "command", "command": callback, "timeout": 5000}
        # Observe SessionStart with the fixture and qualify the compiled callback on BeforeAgent.
        config["hooks"]["BeforeAgent"] = [{"hooks": [hook]}]
    if os.name == "nt":
        return {**hook_env, "ComSpec": str(Path(os.environ["SystemRoot"]) /
                "System32/WindowsPowerShell/v1.0/powershell.exe")}
    return hook_env


def verify_lifecycle(profile, checkout, session):
    events = [json.loads(line) for line in (profile / "lifecycle.jsonl").read_text(
        encoding="utf-8").splitlines()]
    if [event["source"] for event in events] != ["startup", "resume"]:
        raise RuntimeError(f"Gemini did not emit startup and resume events: {events}")
    if any(event["session_id"] != session or Path(event["cwd"]).resolve() != checkout
           for event in events):
        raise RuntimeError("The lifecycle hook reported a different session or checkout")
    transcripts = list((profile / ".gemini" / "tmp").glob(f"*/chats/session-*-{session[:8]}.jsonl"))
    if len(transcripts) != 1:
        raise RuntimeError("The exact conversation did not have one native transcript")
    transcript = transcripts[0]
    reported = [Path(event["transcript_path"]).resolve() for event in events
                if event.get("transcript_path")]
    matching = sum(path == transcript.resolve() for path in reported)
    print(f"{profile.name}: {matching}/{len(reported)} hook transcript paths matched the native JSONL")
    header, *records = [json.loads(line) for line in transcript.read_text(encoding="utf-8").splitlines()]
    if header["sessionId"] != session:
        raise RuntimeError("Gemini stored a different conversation in the transcript")
    messages = {item["id"]: item for item in records if item.get("type") == "gemini"}
    expected = {"input": 2, "output": 3, "cached": 0, "thoughts": 0, "tool": 0, "total": 5}
    if len(messages) != 2 or any(item.get("tokens") != expected for item in messages.values()):
        raise RuntimeError("The two resumed turns did not retain their exact token counts")


def check_angelos_usage(angelos, root, profile, runtime, session):
    if (runtime / "conversation").read_text(encoding="utf-8") != session:
        raise RuntimeError("The Angelos hook did not record the resumed session")
    (profile / "account.json").write_text(json.dumps({
        "name": profile.name, "home": str(profile), "provider": "gemini-cli",
    }), encoding="utf-8")
    (profile / "angelos-gemini-terminal.json").write_text(json.dumps(str(runtime)), encoding="utf-8")
    key = "LOCALAPPDATA" if os.name == "nt" else "XDG_DATA_HOME"
    env = dict(os.environ, ANGELOS_AGENT=str(profile), **{key: str(root)})
    payload = {"jsonrpc": "2.0", "id": 1, "method": "tools/call",
               "params": {"name": "get_usage", "arguments": {"scope": "self"}}}
    with (profile / "angelos-session.lock").open("w+b") as lock:
        if os.name == "nt":
            import msvcrt

            msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl

            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        result = subprocess.run([str(angelos.resolve(strict=True)), "agent", "serve"],
                                env=env, input=json.dumps(payload) + "\n", text=True,
                                encoding="utf-8", capture_output=True, timeout=20, check=True)
    report = json.loads(json.loads(result.stdout)["result"]["content"][0]["text"])
    row, = report["profiles"]
    if (row["thread_id"] != session or not row["is_self"] or row["limits"] is not None or
            row["conversation_tokens"]["total"]["totalTokens"] != 10 or
            row["conversation_tokens"]["last"]["totalTokens"] != 5):
        raise RuntimeError("The Angelos MCP did not report the profile's exact token totals")
    print(f"{profile.name}: Angelos MCP reported both turns for the current session")


def run(command, checkout, env, session_args, prompt):
    return subprocess.run(command + session_args + [
        "--skip-trust", "--model", "gemini-2.5-flash", "--output-format", "stream-json",
        "--prompt", prompt,
    ], cwd=checkout, env=env, text=True, encoding="utf-8", capture_output=True, timeout=45)


def check_turn(server, command, checkout, env, key, session_args, prompt, prior_prompt=None):
    server.received.clear()
    result = run(command, checkout, env, session_args, prompt)
    if result.returncode or "gemini fixture answer" not in result.stdout:
        raise RuntimeError(f"Gemini CLI did not receive the fixture reply: {result.stderr}\n{result.stdout}")
    events = [json.loads(line) for line in result.stdout.splitlines() if line.lstrip().startswith("{")]
    if not any(event.get("type") == "init" and event.get("session_id") == session_args[1]
               for event in events):
        raise RuntimeError("Gemini CLI reported the wrong session ID")
    if not server.received or {header for _, header, _ in server.received} != {key}:
        raise RuntimeError("Gemini used the wrong fixture key")
    if "ANGELOS_FIXTURE_HOOK" in env and not Path(env["ANGELOS_FIXTURE_LIFECYCLE"]).exists():
        raise RuntimeError(f"Gemini lifecycle hook did not execute: {result.stderr}\n{result.stdout}")
    if prior_prompt:
        texts = [part.get("text") for _, _, messages in server.received
                 for message in messages for part in message.get("parts", [])]
        if prior_prompt not in texts:
            raise RuntimeError("Gemini did not carry the original conversation into the resumed turn")


if __name__ == "__main__":
    main()
