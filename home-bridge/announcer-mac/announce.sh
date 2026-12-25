#!/bin/bash
# Advertise a remote Homebridge on the LAN with dns-sd, from a bridge record (see ../contracts).
# Bash 3.2 compatible: runs under macOS /bin/bash.
set -uo pipefail

usage() {
  echo "usage: $(basename "$0") SOURCE [--once] [--dry-run] [--interval SECONDS]" >&2
  exit 2
}

script_dir=$(cd "$(dirname "$0")" && pwd)
validator="$script_dir/../contracts/validate_record.py"

source_arg='' once=0 dry_run=0 interval=60
while [ $# -gt 0 ]; do
  case "$1" in
    --once) once=1 ;;
    --dry-run) dry_run=1 ;;
    --interval) [ $# -ge 2 ] || usage; interval=$2; shift ;;
    --interval=*) interval=${1#*=} ;;
    -*) usage ;;
    *) [ -z "$source_arg" ] || usage; source_arg=$1 ;;
  esac
  shift
done
[ -n "$source_arg" ] || usage
case "$interval" in '' | *[!0-9]*) usage ;; esac
[ "$interval" -ge 1 ] || usage

log() { echo "$(date '+%Y-%m-%dT%H:%M:%S') announce: $*" >&2; }

work=$(mktemp -d "${TMPDIR:-/tmp}/announce.XXXXXX") || exit 1
dns_pid='' sleep_pid=''

stop_dns_sd() {
  if [ -n "$dns_pid" ]; then
    kill "$dns_pid" 2>/dev/null
    wait "$dns_pid" 2>/dev/null
    dns_pid=''
  fi
}

cleanup() {
  if [ -n "$sleep_pid" ]; then kill "$sleep_pid" 2>/dev/null; fi
  stop_dns_sd
  rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# Record -> dns-sd argv, NUL-separated so any character in a value stays inside one argument.
to_argv='
import json, sys
r = json.load(open(sys.argv[1], encoding="utf-8"))
a = r["addresses"]
if len(a) > 1:
    print("warning: dns-sd -P takes one IP; using %s, ignoring %s" % (a[0], ", ".join(a[1:])), file=sys.stderr)
argv = ["dns-sd", "-P", r["instance_name"], "_hap._tcp", "local", str(r["port"]), r["hostname"] + ".local", a[0]]
argv += ["%s=%s" % kv for kv in r["txt"].items()]
if any("\0" in x for x in argv):
    sys.exit("record contains a NUL character")
sys.stdout.write("".join(x + "\0" for x in argv))
'

fetch() {
  case "$source_arg" in
    http://* | https://*) curl -fsSL --max-time 15 -o "$1" "$source_arg" ;;
    *) cat -- "$source_arg" >"$1" ;;
  esac
}

# On success, $work/next.args holds the argv and $work/warn any warnings.
load_record() {
  if ! fetch "$work/record.json"; then
    log "fetch failed: $source_arg"
    return 1
  fi
  if ! python3 -I "$validator" "$work/record.json" 2>"$work/err"; then
    log "invalid record from $source_arg:"
    sed "s|^$work/record.json: |  |" "$work/err" >&2
    return 1
  fi
  if ! python3 -I -c "$to_argv" "$work/record.json" >"$work/next.args" 2>"$work/warn"; then
    log "cannot read record: $(cat "$work/warn")"
    return 1
  fi
}

start_dns_sd() {
  local a args=()
  while IFS= read -r -d '' a; do args+=("$a"); done <"$work/current.args"
  if [ -s "$work/warn" ]; then log "$(cat "$work/warn")"; fi
  log "starting: ${args[*]}"
  "${args[@]}" >&2 &
  dns_pid=$!
}

if [ "$dry_run" = 1 ]; then
  load_record || exit 1
  cat "$work/warn" >&2
  tr '\0' '\n' <"$work/next.args"
  exit 0
fi

if ! command -v dns-sd >/dev/null; then
  log "dns-sd not found on PATH"
  exit 1
fi

while :; do
  if load_record; then
    if ! cmp -s "$work/next.args" "$work/current.args"; then
      [ -f "$work/current.args" ] && log "record changed"
      stop_dns_sd
      mv "$work/next.args" "$work/current.args"
      start_dns_sd
    fi
  elif [ -f "$work/current.args" ]; then
    log "keeping last good record"
  elif [ "$once" = 1 ]; then
    exit 1
  fi

  if [ -n "$dns_pid" ] && ! kill -0 "$dns_pid" 2>/dev/null; then
    wait "$dns_pid" 2>/dev/null
    log "dns-sd exited with status $?; restarting"
    start_dns_sd
  fi

  if [ "$once" = 1 ]; then
    wait "$dns_pid"
    status=$?
    dns_pid=''
    exit "$status"
  fi

  sleep "$interval" &
  sleep_pid=$!
  wait "$sleep_pid"
  sleep_pid=''
done
