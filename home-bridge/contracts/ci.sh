#!/usr/bin/env bash
# Contract check: valid examples pass, invalid examples fail.
set -euo pipefail
cd "$(dirname "$0")"

python3 validate_record.py examples/valid-*.json
python3 -c 'import json, sys; json.load(open(sys.argv[1]))' bridge-record.schema.json

for f in examples/invalid-*.json; do
  if python3 validate_record.py "$f" 2>/dev/null; then
    echo "expected $f to fail validation" >&2
    exit 1
  fi
done
echo "contracts: ok"
