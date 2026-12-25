#!/usr/bin/env bash
# Exporter check: unit and end-to-end tests, stdlib only.
set -euo pipefail
cd "$(dirname "$0")"

python3 -m unittest discover -s tests -v
echo "exporter: ok"
