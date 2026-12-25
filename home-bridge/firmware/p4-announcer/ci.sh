#!/usr/bin/env bash
# P4 firmware check: ESP-IDF build for esp32p4 plus the host test of record.c,
# both inside the official ESP-IDF image. Needs only Docker.
set -euo pipefail

IDF_IMAGE="espressif/idf:v5.5.7"
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)

# The repo is mounted read-only and the project is copied to a fresh directory,
# so local sdkconfig, build/ and managed_components/ never affect the result.
docker run --rm -v "$repo:/repo:ro" "$IDF_IMAGE" bash -euo pipefail -c '
  work=$(mktemp -d)
  mkdir -p "$work/home-bridge/firmware"
  cp -r /repo/home-bridge/contracts "$work/home-bridge/"
  cp -r /repo/home-bridge/firmware/p4-announcer "$work/home-bridge/firmware/"
  cd "$work/home-bridge/firmware/p4-announcer"
  rm -rf build sdkconfig sdkconfig.old managed_components dependencies.lock

  idf.py set-target esp32p4
  idf.py build
  echo "--- resolved components (dependencies.lock)"
  cat dependencies.lock

  command -v cc >/dev/null || { apt-get update -qq && apt-get install -y -qq gcc >/dev/null; }
  bash test/run_host_test.sh "$IDF_PATH/components/json/cJSON" "$work/host-test"
'
echo "p4-announcer: ok"
