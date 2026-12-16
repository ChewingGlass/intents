#!/usr/bin/env bash
# Rebuilds one circuit and checks the committed seeded test verifier.
set -euo pipefail

circuit=${1:?Expected a bunker circuit name}
cd "$(dirname "$0")/../circuits/$circuit"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

xark build . --out "$work/build"
diff -u circuit.digest "$work/build/digest"
xark setup "$work/build" --out "$work/build" --deterministic-rng 4242

mkdir "$work/verifier"
cp verifier/{proof.solana.bin,public_inputs.solana.bin} "$work/verifier/"
xark export "$work/build" --out "$work/verifier" --crate-name "$circuit-verifier"

diff -r --exclude=target --exclude=Cargo.lock verifier "$work/verifier"
