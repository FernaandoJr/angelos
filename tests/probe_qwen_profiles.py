"""Verify native Qwen Code streaming and exact resume with separate profile roots."""

import argparse
from http.server import ThreadingHTTPServer
import json
import os
from pathlib import Path
import subprocess
import tempfile
from threading import Thread
from uuid import uuid4

from probe_acp import profile_environment
from probe_copilot_profiles import CopilotBackend


class QwenBackend(CopilotBackend):
    def response_deltas(self, payload):
        if not self.server.discover_tools:
            return super().response_deltas(payload)
        target = "mcp__angelos__get_usage"
        messages = payload["messages"]
        calls = [call["function"]["name"] for message in messages
                 for call in message.get("tool_calls", [])]
        names = {tool["function"]["name"] for tool in payload.get("tools", []) if "function" in tool}
        if target in names or "tool_call" in calls:
            return super().response_deltas(payload)
        if "tool_search" not in names:
            return super().response_deltas(payload)
        if "tool_search" in calls:
            name, arguments = "tool_call", {"name": target, "arguments": {"scope": "self", "refresh": False}}
        else:
            name, arguments = "tool_search", {"query": f"select:{target}"}
        return [({"role": "assistant", "tool_calls": [{
            "index": 0, "id": f"call_{name}", "type": "function",
            "function": {"name": name, "arguments": json.dumps(arguments)},
        }]}, None), ({}, "tool_calls")]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("node", type=Path)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--angelos", type=Path)
    args = parser.parse_args()
    command = [str(path.resolve(strict=True)) for path in (args.node, args.cli)]
    with (tempfile.TemporaryDirectory(prefix="angelos-qwen-") as temp,
          ThreadingHTTPServer(("127.0.0.1", 0), QwenBackend) as server):
        root = Path(temp).resolve()
        checkout = root / "workspace with spaces"
        checkout.mkdir()
        server.received = []
        server.discover_tools = False
        server.mcp_profile = None
        data = root / ("Angelos" if os.name == "nt" else "angelos")
        accounts = data / "accounts"
        accounts.mkdir(parents=True)
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            profiles = {}
            for label in ("profile-a", "profile-b"):
                profile = accounts / label
                profile.mkdir()
                session = str(uuid4())
                model = f"model-{label}"
                key = f"fixture-key-{label}"
                env = profile_environment(profile, environment={
                    "QWEN_HOME": str(profile / "qwen"),
                    "QWEN_RUNTIME_DIR": str(profile / "runtime"),
                    "OPENAI_API_KEY": key,
                })
                launch = command + [
                    "--safe-mode", "--telemetry=false", "--approval-mode", "plan",
                    "--auth-type", "openai", "--model", model,
                    "--openai-base-url", f"http://127.0.0.1:{server.server_port}/v1",
                    "--output-format", "stream-json", "--prompt", "fixture prompt",
                ]
                route = ("/v1/chat/completions", f"Bearer {key}", model)
                profiles[profile] = (session, launch, env, route)
                check_turn(server, launch + ["--session-id", session], checkout, env, session, route)

            for session, launch, env, route in profiles.values():
                check_turn(server, launch + ["--resume", session], checkout, env, session, route)
                foreign = next(item[0] for item in profiles.values() if item[0] != session)
                server.received.clear()
                result = launch_cli(launch + ["--resume", foreign], checkout, env)
                if result.returncode == 0 or server.received:
                    raise RuntimeError("Qwen did not reject the other profile's session before a model call")
            print("Qwen Code streamed and resumed both isolated profiles, and rejected foreign conversation IDs")
            if args.angelos:
                for profile, (_, launch, env, route) in profiles.items():
                    (profile / "account.json").write_text(json.dumps({
                        "name": profile.name, "home": str(profile), "provider": "qwen-code",
                    }), encoding="utf-8")
                    server.mcp_profile = profile.name
                    server.mcp_result = False
                    platform_key = "LOCALAPPDATA" if os.name == "nt" else "XDG_DATA_HOME"
                    config = json.dumps({"mcpServers": {"angelos": {
                        "command": str(args.angelos.resolve(strict=True)), "args": ["agent", "serve"],
                        "env": {"ANGELOS_AGENT": str(profile), platform_key: str(root)},
                        "includeTools": ["get_usage"], "trust": True,
                    }}})
                    session = str(uuid4())
                    options = [arg for arg in launch if arg != "--safe-mode"]
                    check_turn(server, options + ["--bare", "--mcp-config", config,
                                                  "--session-id", session], checkout, env, session, route)
                    if not server.mcp_result:
                        raise RuntimeError(f"Qwen did not receive MCP usage for {profile.name}")
                    qwen_home = Path(env["QWEN_HOME"])
                    (qwen_home / "settings.json").write_text(json.dumps({
                        "security": {"auth": {"selectedType": "openai"}},
                        "mcpServers": json.loads(config)["mcpServers"],
                    }), encoding="utf-8")
                    (qwen_home / ".env").write_text(
                        f"OPENAI_API_KEY={env['OPENAI_API_KEY']}\n"
                        f"OPENAI_BASE_URL=http://127.0.0.1:{server.server_port}/v1\n"
                        f"OPENAI_MODEL={route[2]}\n", encoding="utf-8",
                    )
                    persisted_env = {key: value for key, value in env.items() if key != "OPENAI_API_KEY"}
                    server.mcp_result = False
                    session = str(uuid4())
                    saved_launch = command + ["--telemetry=false", "--approval-mode", "plan",
                                              "--output-format", "stream-json",
                                              "--prompt", "fixture prompt"]
                    check_turn(server, saved_launch + ["--session-id", session],
                               checkout, persisted_env, session, route)
                    if server.mcp_result:
                        raise RuntimeError("Qwen delivered MCP with saved settings. Requalify the native route.")
                    server.received.clear()
                    bare = launch_cli(saved_launch + ["--bare", "--auth-type", "openai",
                                                      "--session-id", str(uuid4())], checkout, persisted_env)
                    if bare.returncode == 0 or "Missing API key" not in bare.stdout or server.received:
                        raise RuntimeError("Expected bare mode to skip the saved key before a model call")
                    listed = launch_cli(command + ["mcp", "list"], checkout, persisted_env)
                    if listed.returncode or not any(
                        "angelos" in line.lower() and "connected" in line.lower()
                        and "disconnected" not in line.lower()
                        for line in listed.stdout.splitlines()
                    ):
                        raise RuntimeError(f"Qwen did not discover the saved MCP server: {listed.stdout}\n{listed.stderr}")
                    server.mcp_result = False
                    server.received.clear()
                    server.discover_tools = True
                    session = str(uuid4())
                    message = json.dumps({"type": "user", "message": {"role": "user",
                                          "content": [{"type": "text", "text": "fixture MCP probe"}]}})
                    result = subprocess.run(command + ["--telemetry=false", "--approval-mode", "default",
                                                       "--session-id", session, "--input-format", "stream-json",
                                                       "--output-format", "stream-json"],
                                            cwd=checkout, env=persisted_env, input=message + "\n",
                                            capture_output=True, text=True, encoding="utf-8", timeout=45)
                    check_result(result, server.received, session, route)
                    server.discover_tools = False
                    if not server.mcp_result:
                        raise RuntimeError(f"Qwen did not return the Angelos tool result for {profile.name}")
                    print(f"{profile.name}: stream-json used saved auth and returned its Angelos MCP result")
                print("Qwen listed the saved Angelos MCP server as connected in both profiles.")

                workspace_key = "fixture-workspace-override"
                (checkout / ".env").write_text(f"OPENAI_API_KEY={workspace_key}\n", encoding="utf-8")
                server.mcp_profile = None
                for profile, (_, launch, env, route) in profiles.items():
                    # Keep the endpoint pinned to loopback even if Qwen chooses the workspace key.
                    persisted_env = {name: value for name, value in env.items() if name != "OPENAI_API_KEY"}
                    session = str(uuid4())
                    server.received.clear()
                    result = launch_cli(launch + ["--session-id", session], checkout, persisted_env)
                    if result.returncode or "resposta de teste" not in result.stdout:
                        raise RuntimeError(f"Qwen workspace auth probe failed: {result.stderr}\n{result.stdout}")
                    keys = {key for _, key, _ in server.received}
                    if not keys or keys - {route[1], f"Bearer {workspace_key}"}:
                        raise RuntimeError("Qwen used an unexpected credential in the workspace auth probe")
                    print(f"{profile.name}: safe mode used workspace credential: {f'Bearer {workspace_key}' in keys}")
                    settings = Path(env["QWEN_HOME"]) / "settings.json"
                    config = json.loads(settings.read_text(encoding="utf-8"))
                    config["advanced"] = {"excludedEnvVars": ["OPENAI_API_KEY"]}
                    settings.write_text(json.dumps(config), encoding="utf-8")
                    session = str(uuid4())
                    check_turn(server, launch + ["--session-id", session], checkout,
                               persisted_env, session, route)

                (checkout / ".env").unlink()
                scoped = checkout / ".qwen"
                scoped.mkdir()
                (scoped / ".env").write_text(f"OPENAI_API_KEY={workspace_key}\n", encoding="utf-8")
                for profile, (_, launch, env, route) in profiles.items():
                    persisted_env = {name: value for name, value in env.items() if name != "OPENAI_API_KEY"}
                    server.received.clear()
                    result = launch_cli(launch + ["--session-id", str(uuid4())], checkout, persisted_env)
                    if result.returncode or "resposta de teste" not in result.stdout:
                        raise RuntimeError(f"Qwen scoped env probe failed: {result.stderr}\n{result.stdout}")
                    keys = {key for _, key, _ in server.received}
                    if not keys or keys - {route[1], f"Bearer {workspace_key}"}:
                        raise RuntimeError("Qwen used an unexpected credential in the scoped env probe")
                    print(f"{profile.name}: scoped workspace credential bypassed exclusion: "
                          f"{f'Bearer {workspace_key}' in keys}")
        finally:
            server.shutdown()
            worker.join()


def launch_cli(command, checkout, env):
    return subprocess.run(command, cwd=checkout, env=env, capture_output=True,
                          text=True, encoding="utf-8", timeout=45)


def check_turn(server, command, checkout, env, session, route):
    server.received.clear()
    result = launch_cli(command, checkout, env)
    check_result(result, server.received, session, route)


def check_result(result, received, session, route):
    if result.returncode:
        raise RuntimeError(f"Qwen Code failed: {result.stderr or result.stdout}")
    events = [json.loads(line) for line in result.stdout.splitlines() if line.strip()]
    if not any(event.get("session_id") == session for event in events):
        raise RuntimeError(f"Qwen Code did not use expected session {session}: {events}")
    if "resposta de teste" not in result.stdout:
        raise RuntimeError(f"Qwen Code did not return the fixture response: {events}")
    if set(received) != {route}:
        raise RuntimeError(f"Unexpected Qwen routing: {received}")


if __name__ == "__main__":
    main()
