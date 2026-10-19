#!/usr/bin/env python3
"""Offline CLI contract: fake release/download/Git, temporary HOME, no device.

Run: python3 tests/verify-upgrade.py target/debug/switch-use
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile


CURL = r'''#!/bin/sh
case "$*" in
  *api.github.com/*/releases/latest*) printf '{"tag_name":"v99.0.0"}'; exit 0 ;;
esac
output=""
while [ "$#" -gt 0 ]; do
  if [ "$1" = -o ]; then shift; output="$1"; fi
  shift
done
payload='printf ran > "$SWITCH_USE_FIXTURE_HOME/installer-ran"
printf "%s\n" "$SWITCH_USE_VERSION" "$SWITCH_USE_INSTALL_DIR" > "$SWITCH_USE_FIXTURE_HOME/installer-args"
if [ "$SWITCH_USE_FIXTURE_MODE" = installer-failure ]; then exit 9; fi
exit 0
'
if [ "$SWITCH_USE_FIXTURE_MODE" != empty-download-failure ]; then
  if [ -n "$output" ]; then printf '%s' "$payload" > "$output"
  else printf '%s' "$payload"; fi
fi
case "$SWITCH_USE_FIXTURE_MODE" in
  *download-failure) exit 22 ;;
  *) exit 0 ;;
esac
'''

GIT = r'''#!/bin/sh
case "$*" in
  *rev-parse*) printf '%s\n' "$2" ;;
  *pull*) printf refreshed > "$SWITCH_USE_FIXTURE_HOME/skill-refreshed" ;;
  *) exit 3 ;;
esac
'''


def check_case(binary, mode):
    with tempfile.TemporaryDirectory(prefix="switch-upgrade-contract-") as temp:
        root = Path(temp)
        home = root / "home with spaces"
        tools = root / "tools"
        downloads = root / "downloads"
        cache = home / ".cache/switch-use"
        skill = home / ".agents/skills/switch-use"
        for folder in (home, tools, downloads, cache, skill):
            folder.mkdir(parents=True, exist_ok=True)
        (skill / "SKILL.md").write_text("---\nname: switch-use\ndescription: Owned test\n---\n")
        for name, body in (("curl", CURL), ("git", GIT)):
            path = tools / name
            path.write_text(body)
            path.chmod(0o700)
        env = {
            "PATH": str(tools) + os.pathsep + "/usr/bin:/bin",
            "HOME": str(home),
            "XDG_CACHE_HOME": str(home / ".cache"),
            "TMPDIR": str(downloads),
            "CI": "1",
            "SWITCH_USE_FIXTURE_HOME": str(root),
            "SWITCH_USE_FIXTURE_MODE": mode,
        }
        result = subprocess.run([str(binary), "upgrade"], cwd=root, env=env,
                                capture_output=True, text=True, timeout=30)
        success = mode == "success"
        installer_expected = mode in ("success", "installer-failure")
        args = root / "installer-args"
        checks = {
            "exitCode": result.returncode == (0 if success else 2),
            "installerExecution": (root / "installer-ran").exists() == installer_expected,
            "skillRefresh": (root / "skill-refreshed").exists() == success,
            "cacheWrite": (cache / "update-check.json").exists() == success,
            "successMessage": (" -> 99.0.0" in result.stdout) == success,
            "failureMessage": ("install of 99.0.0 failed" in result.stderr) == (not success),
            "temporaryDownloadRemoved": not any(downloads.iterdir()),
            "pinnedVersionAndDirectory": (not installer_expected or
                (args.exists() and args.read_text().splitlines() == ["v99.0.0", str(binary.parent)])),
        }
        return {"mode": mode, "passed": all(checks.values()), "checks": checks,
                "exitCode": result.returncode}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    rows = [check_case(binary, mode) for mode in (
        "empty-download-failure", "partial-download-failure", "installer-failure", "success")]
    print(json.dumps({"passed": all(row["passed"] for row in rows), "cases": rows}, indent=2))
    return 0 if all(row["passed"] for row in rows) else 1


if __name__ == "__main__":
    raise SystemExit(main())
