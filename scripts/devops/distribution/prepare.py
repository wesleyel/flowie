#!/usr/bin/env python3
"""Prepare verified distribution candidates and emit the CI job outputs."""
import json
import os
from pathlib import Path

from distribution import prepare_release, verify_context


def write_outputs(report_file: Path, output: Path, summary: Path) -> None:
    report = json.loads(report_file.read_text(encoding="utf-8"))
    version = report["tag"][1:]
    channel = report["channel"]
    # Only the verified version/channel may enter the GITHUB_OUTPUT protocol.
    verify_context(report_file, version, channel)
    with output.open("a", encoding="utf-8") as file:
        file.write(f"version={version}\nchannel={channel}\n")
    with summary.open("a", encoding="utf-8") as file:
        file.write("All six desktop packages and SHA256SUMS.txt verified against the release workflow's attestations.\n")


def main() -> None:
    runner_temp = Path(os.environ["RUNNER_TEMP"])
    out = runner_temp / "distribution"
    prepare_release(os.environ["TAG"], runner_temp / "flowie-downloads", out)
    write_outputs(out / "report.json", Path(os.environ["GITHUB_OUTPUT"]), Path(os.environ["GITHUB_STEP_SUMMARY"]))


if __name__ == "__main__":
    main()
