"""Verify Gemini CLI profile routing and resume with a loopback Gemini fixture."""

import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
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
        packet = {"candidates": [{"content": {
            "role": "model", "parts": [{"text": "gemini fixture answer"}],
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
    args = parser.parse_args()
    command = [str(path.resolve(strict=True)) for path in (args.node, args.cli)]
    with (tempfile.TemporaryDirectory(prefix="angelos-gemini-") as temp,
          ThreadingHTTPServer(("127.0.0.1", 0), GeminiBackend) as server):
        root = Path(temp).resolve()
        checkout = root / "checkout with spaces"
        checkout.mkdir()
        server.received = []
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            profiles = {}
            for label in ("profile-a", "profile-b"):
                profile = root / label
                profile.mkdir()
                settings = profile / ".gemini"
                settings.mkdir()
                (settings / "settings.json").write_text(json.dumps({
                    "security": {"auth": {"selectedType": "gemini-api-key"}},
                }), encoding="utf-8")
                key = f"fixture-key-{label}"
                session = str(uuid4())
                env = profile_environment(profile, environment={
                    "GEMINI_CLI_HOME": str(profile),
                    "GOOGLE_GEMINI_BASE_URL": f"http://127.0.0.1:{server.server_port}",
                    "GEMINI_API_KEY": key,
                    "GEMINI_TELEMETRY_ENABLED": "false",
                })
                profiles[label] = (session, env, key)
                check_turn(server, command, checkout, env, key, ["--session-id", session], label)
            for label, (session, env, key) in profiles.items():
                check_turn(server, command, checkout, env, key, ["--resume", session], label + "-resume",
                           prior_prompt=label)
                foreign = next(value[0] for value in profiles.values() if value[0] != session)
                server.received.clear()
                result = run(command, checkout, env, ["--resume", foreign], "foreign-session")
                if result.returncode == 0 or server.received:
                    raise RuntimeError("Gemini did not reject the foreign session before calling the model")
            print("Gemini CLI resumed both profiles with their original history and rejected foreign IDs")
        finally:
            server.shutdown()
            worker.join()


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
    if prior_prompt:
        texts = [part.get("text") for _, _, messages in server.received
                 for message in messages for part in message.get("parts", [])]
        if prior_prompt not in texts:
            raise RuntimeError("Gemini did not carry the original conversation into the resumed turn")


if __name__ == "__main__":
    main()
