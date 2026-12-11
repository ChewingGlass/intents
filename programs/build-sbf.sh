#!/usr/bin/env bash
# Builds every program or the selected manifest. The build fails when a frame exceeds 4 KB.
# Use verified-build.sh to produce deployment artifacts.
set -euo pipefail
cd "$(dirname "$0")"

# The release that `solana-release` names, never `active_release`: the 3.1.10 `cargo-build-sbf`
# unlinks the shared rustup SBF toolchains.
solana_bin="${SHIP_SOLANA_BIN:-$HOME/.local/share/solana/install/releases/$(<solana-release)/solana-release/bin}"
[[ -x "$solana_bin/cargo-build-sbf" ]] || { echo "no cargo-build-sbf in $solana_bin; install that release or set SHIP_SOLANA_BIN"; exit 1; }
export PATH="$solana_bin:$PATH"

if [[ "${1-}" == --manifest-path ]]; then
  manifests=("${2:?Expected a manifest path}")
  shift 2
else
  manifests=(*/Cargo.toml)
fi

build() {
  output=$(cargo build-sbf "$@" 2>&1) || { echo "$output"; exit 1; }
  echo "$output" | tail -1

  if echo "$output" | grep -q "overflows the maximum allowed frame space"; then
    echo "$output" | grep "overflows the maximum allowed frame space"
    exit 1
  fi
}

for manifest in "${manifests[@]}"; do
  grep -q cdylib "$manifest" || continue
  build --manifest-path "$manifest" "$@"

  # Temporary. The registry tests load a devnet build too, because only that build has
  # `close_document_account`. This block goes with that instruction after the devnet wipe.
  if [[ "$(basename "$(dirname "$manifest")")" == registry ]]; then
    build --manifest-path "$manifest" --features devnet --sbf-out-dir target/deploy-devnet "$@"
  fi
done
