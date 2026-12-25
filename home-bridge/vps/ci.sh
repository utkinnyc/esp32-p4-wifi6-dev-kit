#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"

env_file="$(mktemp)"
trap 'rm -f "$env_file"' EXIT
cp .env.example "$env_file"

docker compose --env-file "$env_file" config --quiet
python3 -c 'import json, sys; json.load(open(sys.argv[1]))' config.json.example

if command -v shellcheck >/dev/null 2>&1; then
  shellcheck ci.sh
else
  echo "shellcheck not found, skipping"
fi
echo "vps: ok"
