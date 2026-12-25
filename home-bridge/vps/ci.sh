#!/usr/bin/env bash
# Static checks, then an end-to-end check of record-server serving a fixture record.
# Needs Docker with Compose v2, python3, curl, cargo, and host port 8090 free.
set -euo pipefail
cd "$(dirname "$0")"

tmp="$(mktemp -d)"
project="hb-vps-ci-$$-${RANDOM}"
dc() { docker compose -p "$project" --env-file "$tmp/env" "$@"; }
cleanup() {
  dc down --volumes --remove-orphans >/dev/null 2>&1 || true
  rm -rf "$tmp"
}
trap cleanup EXIT
fail() {
  echo "vps: $*" >&2
  dc logs record-server >&2 || true
  exit 1
}
cp .env.example "$tmp/env"

python3 -c 'import json, sys; json.load(open(sys.argv[1]))' config.json.example
if command -v shellcheck >/dev/null 2>&1; then
  shellcheck ci.sh
else
  echo "shellcheck not found, skipping"
fi

# Compose does not open the Dockerfile when rendering, so this passes before exporter/Dockerfile exists.
# The rendered-config check below pins where it must be.
[ -f ../exporter/Dockerfile ] || echo "note: ../exporter/Dockerfile not present; the exporter image is never built here"
dc config --quiet
dc config --format json >"$tmp/config.json"
python3 - "$tmp/config.json" "$(cd .. && pwd -P)" <<'EOF'
import json, os, sys

svc = json.load(open(sys.argv[1]))["services"]
ports = [(name, p) for name, s in svc.items() for p in s.get("ports", [])]

ui = [p for _, p in ports if p["target"] == 8581 or str(p.get("published")) == "8581"]
assert ui and all(p.get("host_ip") == "127.0.0.1" for p in ui), f"8581 must bind 127.0.0.1 only: {ui}"

hap = [p for name, p in ports if name == "homebridge" and p["target"] == 51826]
assert hap and all(str(p.get("published")) == "51826" for p in hap), f"HAP must publish 51826:51826: {hap}"

build = svc["record-exporter"]["build"]
dockerfile = os.path.realpath(os.path.join(build["context"], build["dockerfile"]))
assert dockerfile == os.path.join(sys.argv[2], "exporter", "Dockerfile"), dockerfile
print("rendered config: ok")
EOF

nginx_image="$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["services"]["record-server"]["image"])' "$tmp/config.json")"
dc up -d --no-deps record-server
docker run --rm \
  -v "${project}_records:/records" \
  -v "$(cd ../contracts/examples && pwd -P):/ex:ro" \
  "$nginx_image" cp /ex/valid-paired.json /records/bridge-record.json

base="http://127.0.0.1:8090"
for _ in $(seq 1 30); do
  curl -s -o /dev/null "$base/" && break
  sleep 1
done

code="$(curl -s -o "$tmp/body.json" -D "$tmp/headers" -w '%{http_code}' "$base/bridge-record.json")"
[ "$code" = 200 ] || fail "GET /bridge-record.json: want 200, got $code"
grep -qi '^cache-control: *no-store' "$tmp/headers" || fail "missing Cache-Control: no-store"
cmp -s "$tmp/body.json" ../contracts/examples/valid-paired.json || fail "body differs from the fixture"
cargo run -q --locked --manifest-path ../Cargo.toml -p bridge-record --bin validate-record -- "$tmp/body.json" ||
  fail "served record does not validate"

for path in / /records/bridge-record.json; do
  code="$(curl -s -o /dev/null -w '%{http_code}' "$base$path")"
  [ "$code" = 404 ] || fail "GET $path: want 404, got $code"
done
echo "vps: ok"
