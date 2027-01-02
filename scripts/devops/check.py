#!/usr/bin/env python3
"""Offline DevOps checks: verify workflow entrypoints, shell syntax, and mocked pipeline tests."""
from pathlib import Path
import re
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
DEVOPS = ROOT / "scripts/devops"
SUITES = ("ci", "crates", "distribution", "docker", "release", "web")


def check_layout():
    errors = []
    for workflow in sorted((ROOT / ".github/workflows").glob("*.yml")):
        text = workflow.read_text(encoding="utf-8")
        for lineno, line in enumerate(text.splitlines(), 1):
            if re.match(r"^\s*run:\s*[|>]", line):
                errors.append(f"{workflow.name}:{lineno}: put multi-line run logic in scripts/devops")
            if re.search(r"scripts/(release|distribution|ci)/", line):
                errors.append(f"{workflow.name}:{lineno}: legacy DevOps path")
            # Includes workflow path filters and script arguments, not arbitrary
            # shell parsing. Globs are validated against files in the checkout.
            for ref in re.findall(r"scripts/devops/[a-zA-Z0-9_./*?-]+", line):
                if not any(ROOT.glob(ref)):
                    errors.append(f"{workflow.name}:{lineno}: missing {ref}")
    if errors:
        raise SystemExit("\n".join(errors))


def run(command):
    subprocess.run(command, cwd=ROOT, check=True)


def main():
    check_layout()
    for script in sorted(DEVOPS.rglob("*.sh")):
        run(["bash", "-n", str(script)])
    print("Workflow layout and Bash syntax OK", flush=True)

    pwsh = shutil.which("pwsh")
    if pwsh:
        # Parse files only; never execute a native package/publish script here.
        run([pwsh, "-NoProfile", "-NonInteractive", "-File", "scripts/devops/check-powershell.ps1"])
        print("PowerShell syntax OK", flush=True)
    else:
        print("PowerShell unavailable; native Windows scripts will be checked on the Windows runner.", flush=True)

    run([sys.executable, "-B", "scripts/devops/distribution/distribution.py", "contract"])
    for area in SUITES:
        print(f"DevOps fixtures: {area}", flush=True)
        run([sys.executable, "-B", "-m", "unittest", "discover",
             "-s", str(DEVOPS / area), "-p", "test_*.py", "-v"])


if __name__ == "__main__":
    main()
