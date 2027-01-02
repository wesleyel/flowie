#!/usr/bin/env python3
"""Choose an available iOS 26 Simulator device by family, never an assumed OS minor."""
import json
import re
import sys


def choose(data, family):
    if family not in {"iPhone", "iPad"}:
        raise ValueError("unsupported Simulator family")
    candidates = []
    for runtime, devices in data.get("devices", {}).items():
        match = re.fullmatch(r"com\.apple\.CoreSimulator\.SimRuntime\.iOS-(26(?:-\d+)*)", runtime)
        if not match:
            continue
        version = tuple(map(int, match[1].split("-")))
        for device in devices:
            if device.get("isAvailable") is not True or not device.get("name", "").startswith(family):
                continue
            device_id = device.get("udid", "")
            if not re.fullmatch(r"[0-9A-Fa-f]{8}(?:-[0-9A-Fa-f]{4}){3}-[0-9A-Fa-f]{12}", device_id):
                continue
            # Prefer a full-size device, then higher installed runtime and stable name.
            preferred = "Pro" in device["name"] if family == "iPad" else "iPhone 17" in device["name"]
            candidates.append((version, preferred, device["name"], device_id, device.get("state") == "Booted"))
    if not candidates:
        raise ValueError(f"No available iOS 26 {family} Simulator. Install an iOS 26 runtime in Xcode.")
    _, _, name, device_id, booted = max(candidates)
    return name, device_id, booted


if __name__ == "__main__":
    try:
        name, device_id, booted = choose(json.load(sys.stdin), sys.argv[1])
    except (IndexError, ValueError) as error:
        sys.exit(str(error))
    print(device_id, "booted" if booted else "shutdown")
    print(f"Selected {name} ({device_id})", file=sys.stderr)
