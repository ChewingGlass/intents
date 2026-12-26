#!/usr/bin/env bash
# Builds one program of the commit at HEAD in the Solana Verified Builds image, and prints its hash.
# The image builds at `/build`, so the bytes do not depend on where the repository is. The build uses
# a fresh export of the repository, so the container compiles every crate and reuses no host build.
#
#   ./verified-build.sh registry target/verified/devnet --features devnet
set -euo pipefail

# cargo-build-sbf 4.3.0 with platform-tools v1.57, the image that solana-verify 0.5.2 maps to 4.3.0.
image=docker.io/solanafoundation/solana-verifiable-build@sha256:12fd4c0a0790f0fc41ef74b0cdb6bccc167ba6137eb1adb749bac649481c86bd

library=${1:?usage: verified-build.sh <library> <out-dir> [cargo args...]}
out_dir=${2:?usage: verified-build.sh <library> <out-dir> [cargo args...]}
shift 2

programs=$(cd "$(dirname "$0")" && pwd)
repo=$(git -C "$programs" rev-parse --show-toplevel)
commit=$(git -C "$repo" rev-parse HEAD)
mkdir -p "$out_dir"
out_dir=$(cd "$out_dir" && pwd)
work=$(mktemp -d)

# solana-verify runs `docker`. Podman takes the same arguments.
if ! command -v docker >/dev/null && command -v podman >/dev/null; then
  mkdir "$work/bin"
  ln -s "$(command -v podman)" "$work/bin/docker"
  export PATH="$work/bin:$PATH"
fi

# solana-verify leaves its container running when the build fails. Each build mounts its own export.
cleanup() {
  for container in $(docker ps -q --filter "ancestor=$image"); do
    mounts=$(docker inspect -f '{{range .Mounts}}{{.Source}} {{end}}' "$container" 2>/dev/null || true)
    [[ " $mounts " == *" $work/repo "* ]] && docker kill "$container" >/dev/null 2>&1 || true
  done

  rm -rf "$work"
}
trap cleanup EXIT

mkdir "$work/repo"
git -C "$repo" archive "$commit" | tar -x -C "$work/repo"
solana-verify build "$work/repo" --workspace-path "$work/repo/programs" --library-name "$library" \
  --base-image "$image" --arch v3 -- "$@" 2>&1 | tee "$work/build.log"

# cargo-build-sbf reports a frame over 4 KB and still exits 0.
if grep "overflows the maximum allowed frame space" "$work/build.log"; then
  exit 1
fi

cp "$work/repo/programs/target/deploy/$library.so" "$out_dir/"
echo "commit $commit"
solana-verify get-executable-hash "$out_dir/$library.so"
