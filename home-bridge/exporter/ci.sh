#!/usr/bin/env bash
# Exporter check: fmt, clippy, tests, then the Docker image run against a fixture.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo fmt -p exporter --check
cargo clippy -p exporter --all-targets --locked -- -D warnings
cargo test -p exporter --locked

if ! command -v docker > /dev/null && [ -z "${CI:-}" ]; then
  echo "docker not found: skipping the image build and smoke run (CI runs them)"
  exit 0
fi

image=home-bridge-exporter:ci
docker build -f exporter/Dockerfile -t "$image" .
[ "$(docker image inspect -f '{{.Config.User}}' "$image")" = "0:0" ]

work=$(mktemp -d)
cleanup() {
  docker run --rm --entrypoint rm -v "$work:/w" "$image" -rf /w/storage /w/out > /dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

# Storage as homebridge/homebridge leaves it by default: owned by root, persist/ files mode 0600.
cp -R exporter/tests/fixtures/unpaired "$work/storage"
mkdir "$work/out"
chmod 600 "$work"/storage/persist/*.json
docker run --rm --entrypoint chown -v "$work:/w" "$image" -R 0:0 /w/storage /w/out

docker run --rm --read-only --cap-drop ALL --security-opt no-new-privileges \
  -e RECORD_HOSTNAME=homebridge-vps -e RECORD_ADDRESSES=203.0.113.10 \
  -v "$work/storage:/homebridge:ro" -v "$work/out:/out" \
  "$image" --storage /homebridge --output /out/bridge-record.json

cargo run -q -p bridge-record --bin validate-record --locked -- "$work/out/bridge-record.json"
echo "exporter: ok"
