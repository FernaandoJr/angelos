"""Verify that Copilot ACP keeps two offline BYOK conversation stores apart."""

import argparse
from http.server import ThreadingHTTPServer
import json
import os
from pathlib import Path
import subprocess
import tempfile
from threading import Thread
from uuid import uuid4

from probe_acp import check_saved_session, create_session, probe, profile_environment, request
from probe_opencode_stream import LocalBackend, prompt


class CopilotBackend(LocalBackend):
    def response_deltas(self, payload):
        if self.server.mcp_profile is None:
            return super().response_deltas(payload)
        tool_results = [str(message.get("content", "")) for message in payload["messages"]
                        if message.get("role") == "tool"]
        if tool_results:
            self.server.mcp_result = any(
                self.server.mcp_profile in result and "is_self" in result for result in tool_results
            )
            return super().response_deltas(payload)
        names = [tool["function"]["name"] for tool in payload.get("tools", []) if "function" in tool]
        name = next((name for name in names if name.endswith("get_usage")), None)
        if name is None:
            return super().response_deltas(payload)
        return [({"role": "assistant", "tool_calls": [{
            "index": 0, "id": "call_angelos_usage", "type": "function", "function": {
                "name": name, "arguments": '{"scope":"self","refresh":false}',
            },
        }]}, None), ({}, "tool_calls")]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--node", type=Path, help="Run the npm loader through this Node executable.")
    parser.add_argument("--angelos", type=Path, help="Also exercise the real Angelos MCP server.")
    args = parser.parse_args()
    command = [str(args.executable.resolve(strict=True))]
    if args.node:
        command.insert(0, str(args.node.resolve(strict=True)))

    with (tempfile.TemporaryDirectory(prefix="angelos-copilot-") as temp,
          ThreadingHTTPServer(("127.0.0.1", 0), CopilotBackend) as server):
        root = Path(temp)
        checkout = root / "fixture with spaces"
        checkout.mkdir()

        def overrides(profile):
            return {
                "COPILOT_HOME": str(profile),
                "COPILOT_OFFLINE": "true",
                "COPILOT_AUTO_UPDATE": "false",
                "COPILOT_MODEL": f"fixture/fixture-model-{profile.name}",
            }

        def run(profile, operation):
            return probe(command + ["--acp", "--stdio"], profile, checkout, operation,
                         environment=overrides(profile), startup_timeout=45)

        def first_turn(process, frames):
            session = create_session(process, frames, checkout)
            prompt(process, frames, session, 3)
            return session

        server.received = []
        server.mcp_profile = None
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            data_root = root / "app data"
            app_name = "Angelos" if os.name == "nt" else "angelos"
            accounts = data_root / app_name / "accounts"
            accounts.mkdir(parents=True)
            sessions = {}
            for name in ("profile-a", "profile-b"):
                profile = accounts / name
                profile.mkdir()
                (profile / "providers.json").write_text(json.dumps({
                    "providers": [{
                        "name": "fixture", "type": "openai", "wireApi": "completions",
                        "baseUrl": f"http://127.0.0.1:{server.server_port}/v1",
                        "apiKey": f"fixture-key-{name}",
                    }],
                    "models": [{"provider": "fixture", "id": f"fixture-model-{name}",
                                "capabilities": {"supports": {"toolCalls": True}}}],
                }), encoding="utf-8")
                sessions[profile] = run(profile, first_turn)
            if len(set(sessions.values())) != len(sessions):
                raise RuntimeError("Copilot returned the same conversation for different profiles")
            def verify_isolation(process, frames, own, foreign):
                check_saved_session(process, frames, checkout, own)
                response = request(process, frames, 4, "session/load", {
                    "cwd": str(checkout), "mcpServers": [], "sessionId": foreign,
                })
                if "error" not in response:
                    raise RuntimeError("Copilot loaded a conversation from another profile")

            for profile, own in sessions.items():
                foreign = next(session for session in sessions.values() if session != own)
                run(profile, lambda p, f: verify_isolation(p, f, own, foreign))
            expected = {
                ("/v1/chat/completions", f"Bearer fixture-key-{profile.name}", f"fixture-model-{profile.name}")
                for profile in sessions
            }
            if set(server.received) != expected:
                raise RuntimeError(f"Unexpected Copilot fixture routing: {server.received}")

            for profile in sessions:
                native_id = str(uuid4())
                server.received.clear()
                for _ in range(2):
                    reply = subprocess.run(
                        command + ["--session-id", native_id, "--silent",
                         "--prompt", "fixture prompt"],
                        cwd=checkout, env=profile_environment(profile, environment=overrides(profile)),
                        capture_output=True, text=True, encoding="utf-8", timeout=45,
                    )
                    if reply.returncode:
                        raise RuntimeError(f"Copilot native CLI failed: {reply.stderr or reply.stdout}")
                    if "resposta de teste" not in reply.stdout:
                        raise RuntimeError("Copilot native CLI did not return the fixture reply")
                events = profile / "session-state" / native_id / "events.jsonl"
                turns = sum(json.loads(line).get("type") == "user.message"
                            for line in events.read_text(encoding="utf-8").splitlines())
                if turns != 2:
                    raise RuntimeError(f"Native Copilot session {native_id} recorded {turns} turns")
                route = ("/v1/chat/completions", f"Bearer fixture-key-{profile.name}", f"fixture-model-{profile.name}")
                if set(server.received) != {route}:
                    raise RuntimeError(f"Unexpected native Copilot fixture routing: {server.received}")
            print("Copilot isolated ACP and native conversations and resumed a caller-chosen session ID")
            if args.angelos:
                for profile in sessions:
                    (profile / "account.json").write_text(json.dumps({
                        "name": profile.name, "home": str(profile), "provider": "github-copilot",
                    }), encoding="utf-8")
                for profile in sessions:
                    server.mcp_profile = profile.name
                    server.mcp_result = False
                    platform_key = "LOCALAPPDATA" if os.name == "nt" else "XDG_DATA_HOME"
                    mcp = json.dumps({"mcpServers": {"angelos": {
                        "type": "local", "command": str(args.angelos.resolve(strict=True)),
                        "args": ["agent", "serve"], "tools": ["*"],
                        "env": {"ANGELOS_AGENT": str(profile), platform_key: str(data_root)},
                        "timeout": 120_000,
                    }}})
                    reply = subprocess.run(command + ["--session-id", str(uuid4()), "--silent",
                                            "--additional-mcp-config", mcp, "--allow-tool",
                                            "angelos(get_usage)", "--prompt", "fixture MCP probe"],
                                           cwd=checkout, env=profile_environment(profile, environment=overrides(profile)),
                                           capture_output=True, text=True, encoding="utf-8", timeout=45)
                    if reply.returncode or not server.mcp_result:
                        raise RuntimeError(f"Copilot did not receive MCP usage for {profile.name}: {reply.stderr}")
                print("Copilot called the real Angelos MCP and both tool results identified the correct profile")
        finally:
            server.shutdown()
            worker.join()


if __name__ == "__main__":
    main()
