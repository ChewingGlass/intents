#!/usr/bin/env bash
# Builds every program of this workspace. An SBF frame is 4 KB, and build-sbf only prints a frame
# that overflows it, so this script fails the build on that line. Extra arguments go to each build.
# The bytes depend on the folder of the repository. Deploy the output of `verified-build.sh`.
set -euo pipefail
cd "$(dirname "$0")"

for manifest in */Cargo.toml; do
  grep -q cdylib "$manifest" || continue
  output=$(cargo build-sbf --manifest-path "$manifest" "$@" 2>&1) || { echo "$output"; exit 1; }
  echo "$output" | tail -1

  if echo "$output" | grep -q "overflows the maximum allowed frame space"; then
    echo "$output" | grep "overflows the maximum allowed frame space"
    exit 1
  fi
done
