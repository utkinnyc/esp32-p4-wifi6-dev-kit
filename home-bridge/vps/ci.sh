#!/usr/bin/env bash
# Test the host Caddy route in isolation. No VPS, Docker daemon or system trust changes.
set -euo pipefail
cd "$(dirname "$0")"
tmp=$(mktemp -d)
pid=
cleanup() {
  if [ -n "$pid" ]; then
    kill "$pid" 2>/dev/null || true
    wait "$pid" || true
  fi
  rm -rf "$tmp"
}
trap cleanup EXIT
shellcheck ci.sh
python3 -m json.tool config.json.example >/dev/null

compose=(docker compose)
if ! docker compose version >/dev/null 2>&1; then
  compose=(docker-compose)
fi
export RECORD_DIR="$tmp/records"
mkdir "$RECORD_DIR"
"${compose[@]}" --env-file .env.example config --format json >"$tmp/config.json"
python3 - "$tmp/config.json" <<'PY'
import json, os, sys

svc = json.load(open(sys.argv[1]))["services"]
assert set(svc) == {"homebridge", "record-exporter"}
hb, ex = svc["homebridge"], svc["record-exporter"]
assert not ex.get("ports")
ports = {(p["target"], str(p["published"]), p.get("host_ip")) for p in hb["ports"]}
assert ports == {(51826, "51826", None), (8581, "8581", "127.0.0.1")}, ports
mounts = {m["target"]: m for m in ex["volumes"]}
assert mounts["/homebridge"]["read_only"]
out = mounts["/records"]
assert out["type"] == "bind" and out["source"] == os.environ["RECORD_DIR"]
assert not out.get("read_only") and ex["read_only"] and ex["cap_drop"] == ["ALL"]
build = ex["build"]
dockerfile = os.path.realpath(os.path.join(build["context"], build["dockerfile"]))
assert dockerfile == os.path.realpath("../exporter/Dockerfile") and os.path.isfile(dockerfile)
print("rendered config: ok")
PY

if [ "${GITHUB_ACTIONS:-}" = true ]; then
  curl -fsSL --retry 3 https://github.com/caddyserver/caddy/releases/download/v2.11.9/caddy_2.11.9_linux_amd64.tar.gz -o "$tmp/caddy.tar.gz"
  echo "5b8cb7faf8726a2028ad96a66e54e6e81e8f361bc6175e5d22bbd997cc5177fb  $tmp/caddy.tar.gz" | sha256sum -c -
  tar -xzf "$tmp/caddy.tar.gz" -C "$tmp" caddy
  export PATH="$tmp:$PATH"
fi

cp bridge-record.caddy "$tmp/"
cat >"$tmp/Caddyfile" <<'CADDY'
{
	admin off
	auto_https disable_redirects
	skip_install_trust
}
https://localhost:18443 {
	bind 127.0.0.1
	tls internal
	import bridge-record.caddy 127.0.0.1 {$RECORD_DIR}
}
https://127.0.0.1:18443 {
	bind 127.0.0.1
	tls internal
	import bridge-record.caddy 192.0.2.10 {$RECORD_DIR}
}
CADDY
export XDG_DATA_HOME="$tmp/data" XDG_CONFIG_HOME="$tmp/config"
caddy validate --config "$tmp/Caddyfile"
caddy run --config "$tmp/Caddyfile" >"$tmp/caddy.log" 2>&1 &
pid=$!
ca="$tmp/data/caddy/pki/authorities/local/root.crt"
base=https://localhost:18443
request() {
  curl -q -4 --noproxy '*' --max-time 5 --cacert "$ca" -sS -o "$tmp/body" -D "$tmp/headers" -w '%{http_code}' "$@"
}
for _ in $(seq 1 20); do
  if [ -s "$ca" ] && request "$base/" >/dev/null 2>&1; then break; fi
  kill -0 "$pid" 2>/dev/null || { cat "$tmp/caddy.log"; exit 1; }
  sleep 1
done
check() {
  local expected=$1
  shift
  local code
  code=$(request "$@")
  if [ "$code" != "$expected" ]; then
    echo "expected $expected, got $code for $*"
    cat "$tmp/caddy.log"
    exit 1
  fi
}
url="$base/bridge-record.json"
check 404 "$url"
if curl -q -4 --noproxy '*' -s --max-time 5 "$url" -o /dev/null; then
  echo "unexpected trust for the isolated test CA"
  exit 1
fi
export RECORD_HOSTNAME=homebridge-vps RECORD_ADDRESSES=203.0.113.10,198.51.100.7
for state in unpaired paired; do
  cargo run -q --locked -p exporter -- --storage "../exporter/tests/fixtures/$state" --output "$RECORD_DIR/bridge-record.json"
  check 200 "$url"
  grep -qi '^cache-control: *no-store' "$tmp/headers"
  grep -qi '^content-type: *application/json' "$tmp/headers"
  cmp "$tmp/body" "../exporter/tests/fixtures/expected/$state.json"
  cargo run -q --locked -p bridge-record --bin validate-record -- "$tmp/body"
  CURL_CA_BUNDLE="$ca" NO_PROXY=localhost cargo run -q --locked -p announcer-mac -- "$url" --dry-run >"$tmp/args"
  grep -qx '_hap._tcp' "$tmp/args"
done
touch "$RECORD_DIR/other.json"
check 404 "$base/"
check 404 "$base/other.json"
check 404 -X POST "$url"
check 404 -H 'X-Forwarded-For: 192.0.2.10' https://127.0.0.1:18443/bridge-record.json
echo "vps: ok"
