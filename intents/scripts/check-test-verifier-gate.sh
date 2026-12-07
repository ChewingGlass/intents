#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/../programs"
log=$(mktemp)
trap 'rm -f "$log"' EXIT

cargo tree --locked --edges normal --prefix none -p private-earn >"$log"
cargo tree --locked --edges normal --prefix none --manifest-path ../Cargo.toml \
  -p sdp-intents-service -p sdp-intents-verifier-wasm >>"$log"

if grep -Eq '^bunker-(register|spend-(small|large))-verifier v' "$log"; then
  echo "A release build depends on a seeded test verifier" >&2
  exit 1
fi

if INTENTS_TEST_VERIFIERS= CARGO_TERM_COLOR=never cargo check --locked -p private-earn --features test-private >"$log" 2>&1; then
  echo "The private instructions built without explicit test authorization" >&2
  exit 1
fi

if ! grep -Fq 'The seeded test verifiers require INTENTS_TEST_VERIFIERS=1 for local testing' "$log"; then
  cat "$log" >&2
  exit 1
fi
