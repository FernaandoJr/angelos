"""Verify structured OpenCode streaming and model identity against a local fixture."""

import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import tempfile
from threading import Thread

from probe_acp import create_session, probe, request


class LocalBackend(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.received.append((self.path, self.headers.get("Authorization"), payload["model"]))
        packets = []
        for delta, reason in [
            ({"role": "assistant"}, None),
            ({"content": "resposta "}, None),
            ({"content": "de teste"}, None),
            ({}, "stop"),
        ]:
            packets.append({
                "id": "chatcmpl-angelos-fixture", "object": "chat.completion.chunk",
                "created": 0, "model": payload["model"],
                "choices": [{"index": 0, "delta": delta, "finish_reason": reason}],
            })
        data = "".join(f"data: {json.dumps(packet)}\n\n" for packet in packets) + "data: [DONE]\n\n"
        body = data.encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def run_turn(process, frames, checkout):
    session = create_session(process, frames, checkout)
    chunks = []

    def receive(frame):
        params = frame.get("params", {})
        update = params.get("update", {})
        if frame.get("method") == "session/update" and update.get("sessionUpdate") == "agent_message_chunk":
            if params.get("sessionId") != session:
                raise RuntimeError("Received text for the wrong ACP conversation")
            chunks.append(update["content"]["text"])

    result = request(process, frames, 3, "session/prompt", {
        "sessionId": session, "prompt": [{"type": "text", "text": "fixture prompt"}],
    }, receive)
    if result.get("result", {}).get("stopReason") != "end_turn" or "resposta de teste" not in "".join(chunks):
        raise RuntimeError(f"OpenCode did not stream the expected fixture answer: {result}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    args = parser.parse_args()
    command = [str(args.executable.resolve(strict=True)), "acp", "--pure"]
    with tempfile.TemporaryDirectory(prefix="angelos-opencode-") as temp:
        root = Path(temp)
        checkout = root / "fixture with spaces"
        checkout.mkdir()
        with ThreadingHTTPServer(("127.0.0.1", 0), LocalBackend) as server:
            server.received = []
            worker = Thread(target=server.serve_forever, daemon=True)
            worker.start()
            try:
                for name in ("a", "b"):
                    profile = root / name
                    profile.mkdir()
                    model = f"model-{name}"
                    key = f"fixture-key-{name}"
                    config = {
                        "model": f"fixture/{model}", "enabled_providers": ["fixture"],
                        "provider": {"fixture": {
                            "npm": "@ai-sdk/openai-compatible",
                            "options": {"baseURL": f"http://127.0.0.1:{server.server_port}/v1", "apiKey": key},
                            "models": {model: {"name": model}},
                        }},
                    }
                    probe(command, profile, checkout, lambda p, f: run_turn(p, f, checkout), config)
                expected = [
                    ("/v1/chat/completions", f"Bearer fixture-key-{name}", f"model-{name}")
                    for name in ("a", "b")
                ]
                if set(server.received) != set(expected):
                    raise RuntimeError(f"Unexpected fixture model routing: {server.received}")
                print("OpenCode streamed both local answers using the selected profile's model and fixture key")
            finally:
                server.shutdown()
                worker.join()
