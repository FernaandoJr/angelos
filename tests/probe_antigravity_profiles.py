"""Check Antigravity's unauthenticated ACP boundary and profile MCP configuration."""

import argparse
import os
from pathlib import Path
import subprocess
import tempfile

from probe_acp import probe, profile_environment, request


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--angelos", type=Path, required=True)
    args = parser.parse_args()
    executable = str(args.executable.resolve(strict=True))
    angelos = str(args.angelos.resolve(strict=True))

    with tempfile.TemporaryDirectory(prefix="angelos-antigravity-") as temp:
        root = Path(temp).resolve()
        checkout = root / "workspace with spaces"
        checkout.mkdir()
        first, second = (root / name for name in ("profile-a", "profile-b"))
        for profile in (first, second):
            profile.mkdir()
            status = subprocess.run([executable, "login", "--status"], cwd=checkout,
                                    env=profile_environment(profile), capture_output=True, timeout=30)
            if status.returncode != 1:
                raise RuntimeError(f"Expected native logged-out status, got {status.returncode}")
            def check(process, frames):
                response = request(process, frames, 2, "session/new", {
                    "cwd": str(checkout), "mcpServers": [],
                })
                error = response.get("error", {})
                if error.get("code") != -32000:
                    raise RuntimeError(f"Expected ACP authentication required, got {response}")
            probe([executable, "acp", "--disable-telemetry"], profile, checkout, check, startup_timeout=45)

        def run(profile, *arguments):
            result = subprocess.run([executable, "mcp", *arguments], cwd=checkout,
                                    env=profile_environment(profile), capture_output=True,
                                    encoding="utf-8", text=True, timeout=30)
            if result.returncode:
                raise RuntimeError(f"Antigravity MCP command failed: {result.stderr}")
            return result.stdout

        data_key = "LOCALAPPDATA" if os.name == "nt" else "XDG_DATA_HOME"
        run(first, "add", "--env", f"ANGELOS_AGENT={first}", "--env", f"{data_key}={root}",
            "angelos", angelos, "agent", "serve")
        if "angelos" not in run(first, "list").lower():
            raise RuntimeError("Antigravity did not list the registered server in the owning profile")
        if "angelos" in run(second, "list").lower():
            raise RuntimeError("Antigravity listed the first profile's server in the second profile")
        print("Antigravity required auth in both profiles and isolated their MCP registrations")


if __name__ == "__main__":
    main()
