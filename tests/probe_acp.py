"""Probe an installed ACP agent with disposable data and without sending a prompt."""

import argparse
import json
import os
from pathlib import Path
import queue
import re
import signal
import subprocess
import tempfile
import threading
import time


def read_frames(stream, frames):
    try:
        with stream:
            while line := stream.readline(1024 * 1024 + 1):
                if len(line) > 1024 * 1024 or not line.endswith(b"\n"):
                    raise ValueError("ACP emitted an incomplete or oversized frame")
                frame = json.loads(line)
                if not isinstance(frame, dict) or frame.get("jsonrpc") != "2.0":
                    raise ValueError("ACP emitted an invalid JSON-RPC frame")
                frames.put(frame)
    except (OSError, ValueError) as error:
        frames.put(error)
    finally:
        frames.put(None)


def request(process, frames, request_id, method, params, on_notification=lambda _: None, *, timeout=15):
    packet = {"jsonrpc": "2.0", "id": request_id, "method": method, "params": params}
    process.stdin.write(json.dumps(packet).encode() + b"\n")
    process.stdin.flush()
    deadline = time.monotonic() + timeout
    while True:
        try:
            response = frames.get(timeout=max(0, deadline - time.monotonic()))
        except queue.Empty as error:
            raise RuntimeError(f"{method}: ACP request timed out") from error
        if response is None:
            raise RuntimeError(f"{method}: ACP connection closed")
        if isinstance(response, Exception):
            raise RuntimeError(f"{method}: ACP input could not be read") from response
        if response.get("id") == request_id and "method" not in response:
            return response
        if "id" in response and "method" in response:
            raise RuntimeError(f"{method}: unexpected callback {response['method']}")
        on_notification(response)


def profile_environment(root, config=None, environment=None):
    directories = {
        "HOME": root,
        "USERPROFILE": root,
        "APPDATA": root / "roaming",
        "LOCALAPPDATA": root / "local",
        "XDG_CONFIG_HOME": root / "config",
        "XDG_DATA_HOME": root / "data",
        "XDG_CACHE_HOME": root / "cache",
        "XDG_STATE_HOME": root / "state",
    }
    for directory in directories.values():
        directory.mkdir(exist_ok=True)
    system_keys = {"PATH", "PATHEXT", "SYSTEMROOT", "WINDIR", "TMP", "TEMP", "TMPDIR"}
    env = {key: value for key, value in os.environ.items() if key.upper() in system_keys}
    env.update({key: str(value) for key, value in directories.items()})
    env.update(OPENCODE_DISABLE_MODELS_FETCH="1", OPENCODE_DISABLE_AUTOUPDATE="1")
    if config is not None:
        env["OPENCODE_CONFIG_CONTENT"] = json.dumps(config)
    if environment is not None:
        env.update(environment)
    return env


def probe(argv, root, checkout, operation, config=None, environment=None, *, startup_timeout=15):
    with subprocess.Popen(
        argv, cwd=checkout, env=profile_environment(root, config, environment),
        stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL, start_new_session=os.name == "posix",
    ) as process:
        frames = queue.Queue()
        reader = threading.Thread(target=read_frames, args=(process.stdout, frames), daemon=True)
        reader.start()
        try:
            result = request(process, frames, 1, "initialize", {
                "protocolVersion": 1, "clientCapabilities": {},
                "clientInfo": {"name": "angelos-qualification", "version": "1"},
            }, timeout=startup_timeout)["result"]
            print(json.dumps({
                "protocol": result["protocolVersion"],
                "agent": result.get("agentInfo"),
                "capabilities": result.get("agentCapabilities", {}),
                "auth_methods": [method["id"] for method in result.get("authMethods", [])],
            }))
            return operation(process, frames)
        finally:
            if os.name == "posix":
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
            elif process.poll() is None:
                process.kill()
            process.wait(timeout=5)
            reader.join(timeout=5)


def create_session(process, frames, checkout):
    response = request(process, frames, 2, "session/new", {
        "cwd": str(checkout), "mcpServers": [],
    })
    if "error" in response:
        raise RuntimeError(f"session/new failed with ACP code {response['error']['code']}")
    return response["result"]["sessionId"]


def session_ids(process, frames, checkout):
    response = request(process, frames, 2, "session/list", {"cwd": str(checkout)})
    if "error" in response:
        raise RuntimeError(f"session/list failed with ACP code {response['error']['code']}")
    return {session["sessionId"] for session in response["result"]["sessions"]}


def check_saved_session(process, frames, checkout, expected):
    observed = session_ids(process, frames, checkout)
    if observed != {expected}:
        raise RuntimeError("Session listing did not return the profile's own saved conversation")
    load_params = {"cwd": str(checkout), "mcpServers": [], "sessionId": expected}
    response = request(process, frames, 3, "session/load", load_params)
    if "error" in response:
        raise RuntimeError(f"session/load failed with ACP code {response['error']['code']}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", nargs="+")
    parser.add_argument("--verify-session-store", action="store_true")
    parser.add_argument("--profile-env", action="append", default=[], metavar="NAME",
                        help="Point a documented provider home override at each disposable profile.")
    args = parser.parse_args()
    if any(not re.fullmatch(r"[A-Z][A-Z0-9_]*", key) for key in args.profile_env):
        parser.error("--profile-env accepts uppercase environment variable names")
    executable, *arguments = args.command
    command = [str(Path(executable).resolve(strict=True)), *arguments]
    with tempfile.TemporaryDirectory(prefix="angelos-acp-") as directory:
        root = Path(directory)
        checkout = root / "fixture with spaces"
        checkout.mkdir()
        profiles = [root / label for label in ("profile-a", "profile-b")]
        for profile in profiles:
            profile.mkdir()
        def run(profile, operation):
            overrides = {key: str(profile) for key in args.profile_env}
            return probe(command, profile, checkout, operation, environment=overrides)
        if args.verify_session_store:
            expected = [
                run(profile, lambda p, f: create_session(p, f, checkout))
                for profile in profiles
            ]
            if expected[0] == expected[1]:
                raise RuntimeError("New sessions unexpectedly share an ID")
            for profile, session in zip(profiles, expected):
                run(profile, lambda p, f: check_saved_session(p, f, checkout, session))
            print("Session store survived restart and stayed isolated for both profiles")
        else:
            for profile in profiles:
                run(profile, lambda *_: None)
