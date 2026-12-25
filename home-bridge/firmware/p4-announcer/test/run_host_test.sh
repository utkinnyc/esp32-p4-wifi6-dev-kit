#!/usr/bin/env bash
# Builds main/record.c with the host cc and checks it against the contract fixtures.
# Usage: run_host_test.sh CJSON_DIR OUT_DIR
set -euo pipefail

cjson_dir=$1
out_dir=$2
here=$(cd "$(dirname "$0")/.." && pwd)
examples="$here/../../contracts/examples"

mkdir -p "$out_dir"
cc -std=c99 -O1 -g -w -c "$cjson_dir/cJSON.c" -o "$out_dir/cJSON.o"
cc -std=c99 -O1 -g -Wall -Wextra -Werror -I "$here/main" -I "$cjson_dir" \
  "$here/test/test_record.c" "$here/main/record.c" "$out_dir/cJSON.o" -lm -o "$out_dir/test_record"

shopt -s nullglob
valid=("$examples"/valid-*.json)
invalid=("$examples"/invalid-*.json)
if [ ${#valid[@]} -eq 0 ] || [ ${#invalid[@]} -eq 0 ]; then
  echo "no contract fixtures found in $examples" >&2
  exit 1
fi
"$out_dir/test_record" "${valid[@]}" "${invalid[@]}"
