"""Probe cross-profile Codex resume with the real CLI and disposable homes."""

import argparse
import json
import os
from pathlib import Path
from queue import Empty, Queue
import shutil
import subprocess
from tempfile import TemporaryDirectory
from threading import Thread


class RpcError(RuntimeError):
    pass


class Codex:
    def __init__(self, executable, home, checkout):
        env = dict(os.environ)
        for key in ("CODEX_API_KEY", "OPENAI_API_KEY", "CODEX_ACCESS_TOKEN"):
            env.pop(key, None)
        env.update(CODEX_HOME=str(home), OPENAI_BASE_URL="http://127.0.0.1:1/v1")
        self.process = subprocess.Popen(
            [executable, "app-server", "--listen", "stdio://"],
            cwd=checkout, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL, text=True, encoding="utf-8",
        )
        self.packets = Queue()
        self.next_id = 0
        self.reader = Thread(target=self.read_packets, daemon=True)
        self.reader.start()

    def read_packets(self):
        try:
            for line in self.process.stdout:
                self.packets.put(json.loads(line))
        finally:
            self.packets.put(None)

    def send(self, **packet):
        self.process.stdin.write(json.dumps(packet) + "\n")
        self.process.stdin.flush()

    def wait_for(self, match):
        from time import monotonic

        deadline = monotonic() + 30
        while monotonic() < deadline:
            try:
                packet = self.packets.get(timeout=max(0, deadline - monotonic()))
            except Empty as error:
                raise TimeoutError("Codex did not return the expected packet") from error
            if packet is None:
                raise RuntimeError("Codex app-server closed stdout")
            if match(packet):
                return packet
        raise TimeoutError("Codex did not return the expected packet")

    def call(self, method, params):
        self.next_id += 1
        self.send(id=self.next_id, method=method, params=params)
        packet = self.wait_for(lambda reply: reply.get("id") == self.next_id)
        if "error" in packet:
            raise RpcError(packet["error"])
        return packet["result"]

    def __enter__(self):
        try:
            self.call("initialize", {"clientInfo": {"name": "angelos-resume-probe", "version": "1"}})
            self.send(method="initialized")
        except BaseException:
            self.__exit__()
            raise
        return self

    def __exit__(self, *_):
        self.process.stdin.close()
        try:
            self.process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait(timeout=5)
        self.reader.join(timeout=5)
        self.process.stdout.close()


def verify_resume(executable, home, checkout, thread_id):
    with Codex(executable, home, checkout) as codex:
        thread = codex.call("thread/resume", {"threadId": thread_id, "cwd": str(checkout)})["thread"]
        assert thread["id"] == thread_id
        assert Path(thread["cwd"]).resolve() == checkout.resolve()
        assert Path(thread["path"].removeprefix("\\\\?\\")).resolve().is_relative_to(home.resolve()), (thread["path"], str(home.resolve()))


def probe(executable):
    with TemporaryDirectory(prefix="angelos-codex-resume-") as directory:
        root = Path(directory)
        source, destination, checkout = (root / name for name in ("source", "destination", "checkout"))
        for path in (source, destination, checkout):
            path.mkdir()
        subprocess.run(["git", "init", "-q", str(checkout)], check=True)

        with Codex(executable, source, checkout) as codex:
            thread_id = codex.call("thread/start", {"cwd": str(checkout)})["thread"]["id"]
            turn = codex.call("turn/start", {
                "threadId": thread_id,
                "input": [{"type": "text", "text": "Disposable Angelos protocol probe", "text_elements": []}],
            })["turn"]
            codex.wait_for(lambda packet: packet.get("method") == "turn/completed"
                           and packet["params"]["turn"]["id"] == turn["id"])
            record = codex.call("thread/read", {"threadId": thread_id, "includeTurns": False})["thread"]
            assert record["status"]["type"] in ("idle", "systemError"), record["status"]

        verify_resume(executable, source, checkout, thread_id)
        try:
            verify_resume(executable, destination, checkout, thread_id)
        except RpcError as error:
            detail = error.args[0]
            if detail.get("code") != -32600 or "no rollout found" not in detail.get("message", "").lower():
                raise
            print("Empty destination refused resume because the rollout was absent.", flush=True)
        else:
            raise AssertionError("The empty destination unexpectedly resolved the thread")

        sessions = source / "sessions"
        (rollout,) = sessions.rglob(f"*{thread_id}.jsonl")
        original = rollout.read_bytes()
        copy = destination / "sessions" / rollout.relative_to(sessions)
        copy.parent.mkdir(parents=True)
        shutil.copyfile(rollout, copy)
        verify_resume(executable, destination, checkout, thread_id)
        assert rollout.read_bytes() == original
        print("Copied rollout resumed with the same thread and checkout in the destination home.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--codex", default="codex.exe" if os.name == "nt" else "codex")
    probe(parser.parse_args().codex)
