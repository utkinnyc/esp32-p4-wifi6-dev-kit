#!/usr/bin/env bash
# Mac announcer check: fmt, clippy, tests (fake dns-sd, so it runs on Linux too), shellcheck.
set -euo pipefail
cd "$(dirname "$0")"

cargo fmt -p announcer-mac --check
cargo clippy -p announcer-mac --all-targets --locked -- -D warnings
cargo test -p announcer-mac --locked
shellcheck ci.sh tests/fake-bin/dns-sd
echo "announcer-mac: ok"
