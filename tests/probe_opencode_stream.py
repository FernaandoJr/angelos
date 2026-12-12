"""Verify structured OpenCode streaming and model identity against a local fixture."""

import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import tempfile
from threading import Thread

from probe_acp import probe, request


class LocalBackend(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.received.append((self.path, self.headers.get("Authorization"), payload["model"]))
        packets = []
        for delta, reason in self.response_deltas(payload):
            packets.append({
                "id": "chatcmpl-angelos-fixture", "object": "chat.completion.chunk",
                "created": 0, "model": payload["model"],
                "choices": [{"index": 0, "delta": delta, "finish_reason": reason}],
            })
        if usage := getattr(self.server, "fixture_usage", None):
            packets.append({
                "id": "chatcmpl-angelos-fixture", "object": "chat.completion.chunk",
                "created": 0, "model": payload["model"], "choices": [], "usage": usage,
            })
        data = "".join(f"data: {json.dumps(packet)}\n\n" for packet in packets) + "data: [DONE]\n\n"
        body = data.encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def response_deltas(self, payload):
        return [
            ({"role": "assistant"}, None),
            ({"content": "resposta "}, None),
            ({"content": "de teste"}, None),
            ({}, "stop"),
        ]


def run_turn(process, frames, checkout, model):
    setup = request(process, frames, 2, "session/new", {
        "cwd": str(checkout), "mcpServers": [],
    })["result"]
    session = setup["sessionId"]
    selector = next(option for option in setup["configOptions"] if option.get("category") == "model")
    expected_model = f"fixture/{model}"
    choices = [
        item["value"]
        for option in selector["options"]
        for item in option.get("options", [option])
    ]
    if set(choices) != {"fixture/default-model", expected_model} or selector["currentValue"] != "fixture/default-model":
        raise RuntimeError(f"Unexpected profile model selector: {selector}")
    updated = request(process, frames, 3, "session/set_config_option", {
        "sessionId": session, "configId": selector["id"], "value": expected_model,
    })["result"]
    current = next(option["currentValue"] for option in updated["configOptions"] if option["id"] == selector["id"])
    if current != expected_model:
        raise RuntimeError(f"Model selection returned {current}, expected {expected_model}")
    prompt(process, frames, session, 4)
    return session


def prompt(process, frames, session, request_id):
    chunks = []

    def receive(frame):
        params = frame.get("params", {})
        update = params.get("update", {})
        if frame.get("method") == "session/update" and update.get("sessionUpdate") == "agent_message_chunk":
            if params.get("sessionId") != session:
                raise RuntimeError("Received text for the wrong ACP conversation")
            chunks.append(update["content"]["text"])

    result = request(process, frames, request_id, "session/prompt", {
        "sessionId": session, "prompt": [{"type": "text", "text": "fixture prompt"}],
    }, receive)
    if result.get("result", {}).get("stopReason") != "end_turn" or "resposta de teste" not in "".join(chunks):
        raise RuntimeError(f"Agent did not stream the expected fixture answer: {result}")


def resume_turn(process, frames, checkout, session, model):
    setup = request(process, frames, 2, "session/load", {
        "cwd": str(checkout), "mcpServers": [], "sessionId": session,
    })["result"]
    selector = next(option for option in setup["configOptions"] if option.get("category") == "model")
    if selector["currentValue"] != f"fixture/{model}":
        raise RuntimeError(f"Reopened session {session} selected {selector['currentValue']}")
    prompt(process, frames, session, 3)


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
                        "model": "fixture/default-model", "enabled_providers": ["fixture"],
                        "provider": {"fixture": {
                            "npm": "@ai-sdk/openai-compatible",
                            "options": {"baseURL": f"http://127.0.0.1:{server.server_port}/v1", "apiKey": key},
                            "models": {model: {"name": model}, "default-model": {"name": "Default"}},
                        }},
                    }
                    expected = ("/v1/chat/completions", f"Bearer {key}", model)
                    session = probe(command, profile, checkout, lambda p, f: run_turn(p, f, checkout, model), config)
                    if set(server.received) != {expected}:
                        raise RuntimeError(f"Unexpected initial turn routing: {server.received}")
                    server.received.clear()
                    probe(command, profile, checkout, lambda p, f: resume_turn(p, f, checkout, session, model), config)
                    if set(server.received) != {expected}:
                        raise RuntimeError(f"Unexpected resumed turn routing: {server.received}")
                    server.received.clear()
                print("OpenCode retained the selected model and profile routing after restarting both sessions")
            finally:
                server.shutdown()
                worker.join()
