#!/usr/bin/env bash
# Mac announcer check: shellcheck and layer-1 tests. Runs on stock ubuntu-24.04 (fake dns-sd).
set -euo pipefail
cd "$(dirname "$0")"

shellcheck announce.sh ci.sh tests/run.sh tests/fake-bin/dns-sd
bash tests/run.sh
echo "announcer-mac: ok"
