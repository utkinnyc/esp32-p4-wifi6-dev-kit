#!/bin/bash
# Layer 1 tests for announce.sh: mock records, a local HTTP server and a fake dns-sd.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
announce="$here/../announce.sh"
examples="$here/../../contracts/examples"
tmp=$(mktemp -d "${TMPDIR:-/tmp}/announce-test.XXXXXX")
export FAKE_DNS_SD_LOG="$tmp/log"
mkdir "$FAKE_DNS_SD_LOG"
export PATH="$here/fake-bin:$PATH"

# The real dns-sd would advertise on the LAN; refuse to run unless the stub wins.
if [ "$(command -v dns-sd)" != "$here/fake-bin/dns-sd" ]; then
  echo "fake dns-sd is not first on PATH" >&2
  exit 1
fi

bg_pids=''
teardown() {
  local p
  for p in $bg_pids $(cat "$FAKE_DNS_SD_LOG/starts" 2>/dev/null); do
    kill "$p" 2>/dev/null || true
  done
  wait 2>/dev/null || true
  rm -rf "$tmp"
}
trap teardown EXIT

failures=0
ok() { echo "ok - $*"; }
not_ok() { echo "not ok - $*" >&2; failures=$((failures + 1)); }
check() { # check DESCRIPTION CMD...
  local d=$1
  shift
  if "$@"; then ok "$d"; else not_ok "$d"; fi
}

wait_for() { # wait_for SECONDS CMD...
  local n=$(($1 * 10))
  shift
  while [ "$n" -gt 0 ]; do
    if "$@"; then return 0; fi
    sleep 0.1
    n=$((n - 1))
  done
  return 1
}
starts() { if [ -f "$FAKE_DNS_SD_LOG/starts" ]; then wc -l <"$FAKE_DNS_SD_LOG/starts" | tr -d ' '; else echo 0; fi; }
starts_at_least() { [ "$(starts)" -ge "$1" ]; }
nth_pid() { sed -n "${1}p" "$FAKE_DNS_SD_LOG/starts"; }
alive() { kill -0 "$1" 2>/dev/null; }
dead() { ! kill -0 "$1" 2>/dev/null; }
argv_matches() { # argv_matches PID EXPECTED_FILE (one argument per line, starting with argv[0])
  tr '\0' '\n' <"$FAKE_DNS_SD_LOG/$1.argv" | cmp -s - <(tail -n +2 "$2")
}
exits_with() { # exits_with CODE PID
  local rc=0
  wait "$2" || rc=$?
  [ "$rc" = "$1" ]
}

# --- dry run against the contract examples
for f in "$examples"/valid-*.json; do
  name=$(basename "$f" .json)
  out="$tmp/$name.out"
  rc=0
  "$announce" "$f" --dry-run >"$out" 2>"$tmp/$name.err" || rc=$?
  check "dry-run $name exits 0" [ "$rc" = 0 ]
  check "dry-run $name argv matches expected" cmp -s "$out" "$here/expected/$name.args"
done
check "dry-run warns when the record has several addresses" grep -q 'warning: dns-sd -P takes one IP' "$tmp/valid-paired.err"
check "dry-run special characters stay one argument per line" \
  # shellcheck disable=SC2016 # expanded by the inner sh
  sh -c '"$1" "$2" --dry-run 2>/dev/null | cmp -s - "$3"' _ "$announce" "$here/fixtures/special-chars.json" "$here/expected/special-chars.args"

# --- invalid or missing records never start dns-sd
for f in "$examples"/invalid-*.json; do
  name=$(basename "$f" .json)
  rc=0
  out=$("$announce" "$f" --dry-run 2>/dev/null) || rc=$?
  check "dry-run $name exits non-zero" [ "$rc" != 0 ]
  check "dry-run $name prints no argv" [ -z "$out" ]
  rc=0
  "$announce" "$f" --once 2>/dev/null || rc=$?
  check "--once $name exits non-zero" [ "$rc" != 0 ]
done
rc=0
"$announce" "$tmp/does-not-exist.json" --once 2>/dev/null || rc=$?
check "--once with a missing file exits non-zero" [ "$rc" != 0 ]
check "dns-sd never started for bad records" [ "$(starts)" = 0 ]
rc=0
"$announce" 2>/dev/null || rc=$?
check "no SOURCE is a usage error" [ "$rc" = 2 ]
rc=0
"$announce" x --interval 0 2>/dev/null || rc=$?
check "--interval 0 is a usage error" [ "$rc" = 2 ]

# --- fetch over HTTP
python3 -I -c '
import functools, http.server, sys
class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *a):
        pass
h = functools.partial(Quiet, directory=sys.argv[1])
s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), h)
print(s.server_address[1], flush=True)
s.serve_forever()
' "$examples" >"$tmp/port" &
bg_pids="$bg_pids $!"
if wait_for 10 test -s "$tmp/port"; then
  url="http://127.0.0.1:$(cat "$tmp/port")"
  check "dry-run over HTTP matches expected" \
    # shellcheck disable=SC2016 # expanded by the inner sh
    sh -c '"$1" "$2" --dry-run 2>/dev/null | cmp -s - "$3"' _ "$announce" "$url/valid-unpaired.json" "$here/expected/valid-unpaired.args"
  rc=0
  "$announce" "$url/missing.json" --once 2>/dev/null || rc=$?
  check "--once with HTTP 404 exits non-zero" [ "$rc" != 0 ]
else
  not_ok "HTTP test server did not start"
fi

# --- --once: special characters reach dns-sd as single arguments; TERM stops dns-sd
"$announce" "$here/fixtures/special-chars.json" --once 2>"$tmp/once.err" &
once_pid=$!
bg_pids="$bg_pids $once_pid"
if wait_for 5 starts_at_least 1; then
  p=$(nth_pid 1)
  check "--once passes special characters as single arguments" argv_matches "$p" "$here/expected/special-chars.args"
  kill -TERM "$once_pid"
  check "--once exits 143 on TERM" exits_with 143 "$once_pid"
  check "--once stops dns-sd on exit" wait_for 3 dead "$p"
else
  not_ok "--once did not start dns-sd"
fi

# --- INT (Ctrl-C) also stops dns-sd; job control keeps SIGINT from being ignored in the background job
base=$(starts)
rc=0
bash -c 'set -m; "$1" "$2" --once 2>/dev/null & p=$!; for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
  [ -s "$3" ] && [ "$(wc -l <"$3")" -gt "$4" ] && break; sleep 0.25; done; kill -INT "$p"; wait "$p"' \
  _ "$announce" "$examples/valid-unpaired.json" "$FAKE_DNS_SD_LOG/starts" "$base" 2>/dev/null || rc=$?
check "--once exits 130 on INT" [ "$rc" = 130 ]
if starts_at_least $((base + 1)); then
  check "--once stops dns-sd on INT" wait_for 3 dead "$(nth_pid $((base + 1)))"
else
  not_ok "--once did not start dns-sd before INT"
fi

# --- polling: restart on change, keep last good record, revive dns-sd, clean up
base=$(starts)
rec="$tmp/record.json"
cp "$examples/valid-unpaired.json" "$rec"
mkdir "$tmp/poll-tmp"
TMPDIR="$tmp/poll-tmp" "$announce" "$rec" --interval 1 2>"$tmp/poll.err" &
poll_pid=$!
bg_pids="$bg_pids $poll_pid"
if wait_for 5 starts_at_least $((base + 1)); then
  p1=$(nth_pid $((base + 1)))
  check "poll: first start uses the unpaired record" argv_matches "$p1" "$here/expected/valid-unpaired.args"

  cp "$examples/valid-paired.json" "$rec.new" && mv "$rec.new" "$rec"
  if wait_for 5 starts_at_least $((base + 2)); then
    p2=$(nth_pid $((base + 2)))
    check "poll: restart uses the paired record" argv_matches "$p2" "$here/expected/valid-paired.args"
    check "poll: old dns-sd stopped on restart" wait_for 3 dead "$p1"

    cp "$examples/invalid-bad-txt.json" "$rec.new" && mv "$rec.new" "$rec"
    sleep 2.5
    check "poll: invalid record keeps the last good one running" alive "$p2"
    rm -f "$rec"
    sleep 2.5
    check "poll: failed fetch keeps the last good one running" alive "$p2"
    cp "$examples/valid-paired.json" "$rec"
    sleep 2.5
    check "poll: no restart while the record is unchanged" [ "$(starts)" = $((base + 2)) ]
    check "poll: logged the keep-last-good path" grep -q 'keeping last good record' "$tmp/poll.err"

    kill "$p2"
    if wait_for 5 starts_at_least $((base + 3)); then
      check "poll: dead dns-sd is restarted with the same record" argv_matches "$(nth_pid $((base + 3)))" "$here/expected/valid-paired.args"
    else
      not_ok "poll: dead dns-sd was not restarted"
    fi
  else
    not_ok "poll: record change did not restart dns-sd"
  fi

  kill -TERM "$poll_pid"
  check "poll: exits 143 on TERM" exits_with 143 "$poll_pid"
  all_dead=1
  while read -r p; do
    wait_for 3 dead "$p" || all_dead=0
  done < <(sed -n "$((base + 1)),\$p" "$FAKE_DNS_SD_LOG/starts")
  check "poll: no dns-sd left running after exit" [ "$all_dead" = 1 ]
  check "poll: temp dir removed" [ -z "$(ls -A "$tmp/poll-tmp")" ]
else
  not_ok "poll: dns-sd never started"
fi

if [ "$failures" -gt 0 ]; then
  echo "$failures test(s) failed; logs:" >&2
  cat "$tmp"/*.err >&2 2>/dev/null || true
  exit 1
fi
echo "announcer-mac tests: all passed"
