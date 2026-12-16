#!/usr/bin/env bash
# Lists every exception to the workspace lints, so one command shows each place where a rule is set
# aside. It fails when the WebAssembly verifier's own lint table drifts from the workspace table.
set -euo pipefail
cd "$(dirname "$0")/.."

# An attribute that rustfmt splits over several lines prints as one line.
echo "Lint attributes in the Rust sources:"
find crates programs -name target -prune -o -name '*.rs' -print0 | sort -z | xargs -0 awk '
  /#!?\[(allow|expect)\(|cfg_attr\(.*(allow|expect)\(/ { open = 1; text = ""; start = FNR }
  open { line = $0; sub(/^[ \t]+/, "", line); text = text (text == "" ? "" : " ") line }
  open && /\)\]/ { print FILENAME ":" start ": " text; open = 0 }
'

echo
echo "Comments over the length budget:"
grep -rn --exclude-dir=target --exclude-dir=node_modules 'allow-verbose:' crates programs || true

# The verifier needs `#[no_mangle]`, so it denies `unsafe_code` and does not forbid it. Apart from
# that, and from the check-cfg of the programs, its table is the workspace table.
section() {
  awk -v header="$2" '$0 == header { inside = 1; next } /^\[/ { inside = 0 } inside && NF && !/^#/' "$1"
}

verifier=crates/sdk/verifier-wasm/Cargo.toml
drift=$(
  diff <(section Cargo.toml '[workspace.lints.rust]' | grep -vE '^(unsafe_code|unexpected_cfgs) ') \
    <(section "$verifier" '[lints.rust]' | grep -v '^unsafe_code ') || true
  diff <(section Cargo.toml '[workspace.lints.clippy]') <(section "$verifier" '[lints.clippy]') || true
)

if [ -n "$drift" ]; then
  echo
  echo "$verifier does not hold the workspace lints:" >&2
  echo "$drift" >&2
  exit 1
fi
