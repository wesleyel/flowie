#!/usr/bin/env bash
set -euo pipefail
script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd -- "$script_dir/../../.." && pwd)"
python3 -B "$script_dir/distribution.py" contract --root "$root"
python3 -B -m unittest discover -s "$script_dir" -v
for script in "$script_dir/"*.sh; do bash -n "$script"; done
