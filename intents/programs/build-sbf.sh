#!/usr/bin/env bash
# Builds every program or the selected manifest. The build fails when a frame exceeds 4 KB.
# Use verified-build.sh to produce deployment artifacts.
set -euo pipefail
cd "$(dirname "$0")"

if [[ "${1-}" == --manifest-path ]]; then
  manifests=("${2:?Expected a manifest path}")
  shift 2
else
  manifests=(*/Cargo.toml)
fi

for manifest in "${manifests[@]}"; do
  grep -q cdylib "$manifest" || continue
  output=$(cargo build-sbf --manifest-path "$manifest" "$@" 2>&1) || { echo "$output"; exit 1; }
  echo "$output" | tail -1

  if echo "$output" | grep -q "overflows the maximum allowed frame space"; then
    echo "$output" | grep "overflows the maximum allowed frame space"
    exit 1
  fi
done
