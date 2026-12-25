#!/usr/bin/env bash
# Contract check: bridge-record crate (fmt, clippy, tests), then the CLI against the examples.
set -euo pipefail
cd "$(dirname "$0")"

cargo fmt -p bridge-record --check
cargo clippy -p bridge-record --all-targets --locked -- -D warnings
cargo test -p bridge-record --locked

validate() { cargo run -q -p bridge-record --bin validate-record --locked -- "$@"; }
validate examples/valid-*.json
for f in examples/invalid-*.json; do
  if validate "$f" 2>/dev/null; then
    echo "expected $f to fail validation" >&2
    exit 1
  fi
done
echo "contracts: ok"
