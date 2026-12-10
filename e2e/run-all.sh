#!/usr/bin/env bash
# Runs e2e scripts, each on its own new surfnet that forks mainnet. With pasta and unshare, each
# script runs in its own network, mount and PID namespace, so the scripts run at the same time and
# their fixed ports never meet a process on the host. When a script ends, its namespace ends, and
# every process in it stops.
#
#   e2e/run-all.sh [--doppler] [--build] [script ...] [-- flag ...]     default: run.mjs squads.mjs
#
# `--build` first builds the programs, the verifier and the binaries, and fetches Zolana. Each flag
# after `--` goes to every script, such as `-- --skip=ondo` or `-- --profile`. `--doppler` or
# DOPPLER=1 runs again under `doppler run` with the project `intents` and the config `dev_personal`,
# as `scripts/rpc.mjs` does.
#
# E2E_LOGS names the folder for the logs (default `target/e2e-logs`). E2E_PROFILE=1 prints a
# profile. E2E_SLOT_TIME sets the surfnet's slot time in milliseconds (default 200). A blockhash
# expires after 150 slots, so a shorter slot can expire a provider's signed transaction before it
# is sent. The run puts the Solana release that `programs/solana-release` names first on the PATH,
# as `programs/build-sbf.sh` does. SHIP_SOLANA_BIN names another folder of the release.
#
# The surfnet forks mainnet through the datasource proxy. The proxy reads its upstream from
# E2E_UPSTREAM, else from MAINNET_RPC_URL with RPC_KEY, else it uses the public mainnet RPC. Only
# the proxy gets these variables, in its environment.
#
# A bunker script (`bunker*.mjs`) runs against the playground's stack, as after `just
# playground-kora`: the script's run funds the playground wallets, publishes the definitions, and
# starts the test provider, the local wallet, and the service with a local Kora. Kora sponsors the
# opens and the key registrations of the owners that `sponsoredOwners` in `surfnet.mjs` names.
# E2E_KORA names Kora. The default is `target/kora-bin/kora`, else the main worktree's when it holds
# the revision that `build-kora.mjs` pins. `--build` makes it with `build-kora.mjs` when both are
# missing. Each namespace mounts its own `target/playground`, so two runs never share a wallet.
# `bunker-private.mjs` also needs the WebAssembly prover (`just build-prover`) and Zolana.
#
# Each run reads the mainnet accounts that the last run cloned in a few batched calls at its
# start. Their addresses live in `target/e2e-cache` (E2E_CACHE). Delete the folder to start over.
# E2E_CACHE=off lets the surfnet clone each account from mainnet when it first needs it.
set -euo pipefail

INTENTS=$(cd "$(dirname "$0")/.." && pwd)
SELF="$INTENTS/e2e/run-all.sh"
LOGS=${E2E_LOGS:-$INTENTS/target/e2e-logs}
SLOT_TIME=${E2E_SLOT_TIME:-200}
CACHE=${E2E_CACHE:-$INTENTS/target/e2e-cache}
RPC=http://127.0.0.1:8899
SERVICE=http://127.0.0.1:8787
OWN_KORA=$INTENTS/target/kora-bin/kora

# The release that `solana-release` names, never `active_release`, as `programs/build-sbf.sh` uses.
SOLANA_BIN="${SHIP_SOLANA_BIN:-$HOME/.local/share/solana/install/releases/$(<"$INTENTS/programs/solana-release")/solana-release/bin}"
[[ -x "$SOLANA_BIN/solana" ]] || { echo "no solana in $SOLANA_BIN; install that release or set SHIP_SOLANA_BIN"; exit 1; }
export PATH="$SOLANA_BIN:$PATH"

# A new worktree has no Kora, which takes minutes to build. The main worktree's Kora serves when it
# holds the pinned revision.
default_kora() {
  local main revision
  main=$(git -C "$INTENTS" worktree list --porcelain | sed -n '1s/^worktree //p')
  revision=$(sed -n 's/^const REVISION = "\([0-9a-f]*\)";$/\1/p' "$INTENTS/programs/tools/build-kora.mjs")

  if [[ ! -x $OWN_KORA && -x $main/intents/target/kora-bin/kora ]] \
    && grep -q "\"revision\": \"$revision\"" "$main/intents/target/kora-bin/source.json" 2> /dev/null; then
    echo "$main/intents/target/kora-bin/kora"
  else
    echo "$OWN_KORA"
  fi
}

KORA=${E2E_KORA:-$(default_kora)}

healthy() {
  curl -s -m 2 "$RPC" -H 'content-type: application/json' -d '{"jsonrpc":"2.0","id":1,"method":"getHealth"}' | grep -q ok
}

answers() {
  curl -s -m 2 -o /dev/null "$1"
}

# The playground's stack in the background, which a bunker script runs against. It returns once the
# service and the local wallet answer.
playground() {
  local script=$1 logs=$2
  node "$INTENTS/e2e/playground.mjs" "$RPC" > "$logs/playground.log" 2>&1 \
    || { echo "$script: the playground setup failed"; tail -n 5 "$logs/playground.log"; return 1; }

  (cd "$INTENTS" && exec node programs/tools/zolana-services.mjs "$RPC" > "$logs/zolana.log" 2>&1) &
  (cd "$INTENTS" && exec node adapters/jupiter.mjs > "$logs/jupiter.log" 2>&1) &
  (cd "$INTENTS" && exec ./target/debug/sdp-intents-test-provider "$RPC" > "$logs/test-provider.log" 2>&1) &
  (cd "$INTENTS" && exec ./target/debug/sdp-intents-local-wallet --rpc "$RPC" --wallets target/playground/wallets \
    --ring-indexer http://127.0.0.1:8784 --ring-asset EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v \
    > "$logs/local-wallet.log" 2>&1) &
  (cd "$INTENTS" && exec node programs/tools/playground-service.mjs "$RPC" "$KORA" > "$logs/service.log" 2>&1) &

  for _ in $(seq 1 600); do answers "$SERVICE/v1/registry" && answers http://127.0.0.1:8794/wallets && return 0; sleep 0.1; done
  echo "$script: the playground did not start"
  tail -n 5 "$logs/service.log" "$logs/local-wallet.log"
  return 1
}

# Starts the datasource proxy and the surfnet, places the programs, and runs the script. It runs as
# the first process of a PID namespace, or alone on the host, so it starts nothing that outlives it.
inside() {
  local script=$1 logs=$2
  rm -rf "$logs" && mkdir -p "$logs/surfpool" "$logs/tmp"
  # Photon keeps its database in the temporary folder, so each run needs its own.
  export TMPDIR="$logs/tmp"
  trap 'kill $(jobs -p) 2>/dev/null || true' EXIT

  local manifest=()
  [[ $CACHE != off ]] && mkdir -p "$CACHE" && manifest=("$CACHE/${script%.mjs}-accounts.json")
  node "$INTENTS/e2e/datasource.mjs" 8898 "$logs/datasource.jsonl" "${manifest[@]}" 2> "$logs/datasource.log" &
  unset E2E_UPSTREAM MAINNET_RPC_URL RPC_URL RPC_KEY

  local proxy_up=0
  for _ in $(seq 1 100); do curl -s -m 1 -o /dev/null http://127.0.0.1:8898 && proxy_up=1 && break; sleep 0.05; done
  [[ $proxy_up == 1 ]] || { echo "$script: the datasource proxy did not start"; tail -n 3 "$logs/datasource.log"; return 1; }
  echo "$script: $(head -n 1 "$logs/datasource.log")"

  (cd "$logs/surfpool" && exec surfpool start --rpc-url http://127.0.0.1:8898 --slot-time "$SLOT_TIME" \
    --no-tui --no-studio --no-deploy --airdrop-amount 0 > "$logs/surfpool.log" 2>&1) &

  for _ in $(seq 1 600); do healthy && break; sleep 0.1; done
  healthy || { echo "$script: the surfnet did not start"; return 1; }

  local attempt setup=$SECONDS
  for attempt in 1 2 3; do
    node "$INTENTS/programs/tools/deploy-surfnet.mjs" "$RPC" > "$logs/deploy.log" 2>&1 && break
    [[ $attempt == 3 ]] && { echo "$script: the deploy failed"; tail -n 5 "$logs/deploy.log"; return 1; }
  done

  if [[ $script == bunker* ]]; then
    playground "$script" "$logs" || return 1
  fi

  local started=$SECONDS status=0
  export E2E_STABLE_KEYS=1 E2E_OUT="$logs/out"
  mkdir -p "$E2E_OUT"
  # shellcheck disable=SC2086 # E2E_FLAGS holds one word per flag.
  E2E_DATASOURCE_LOG="$logs/datasource.jsonl" node "$INTENTS/e2e/$script" "$RPC" $E2E_FLAGS > "$logs/e2e.log" 2>&1 || status=$?
  local checks
  checks=$(grep -c '^  ok: ' "$logs/e2e.log" || true)
  echo "$script: exit $status after $((SECONDS - started)) s, $checks checks, deploy $((started - setup)) s (log $logs/e2e.log)"

  return "$status"
}

if [[ ${1-} == --inside ]]; then
  inside "$2" "$3"
  exit
fi

wants_doppler() {
  [[ ${DOPPLER-} == 1 ]] && return 0
  local arg
  for arg in "$@"; do
    [[ $arg == -- ]] && return 1
    [[ $arg == --doppler ]] && return 0
  done
  return 1
}

if wants_doppler "$@" && [[ ${INTENTS_DOPPLER_WRAPPED-} != 1 ]]; then
  scope=()
  [[ -n ${DOPPLER_SCOPE-} ]] && scope=(--scope "$DOPPLER_SCOPE")
  doppler=(doppler run "${scope[@]}" --project intents --config "${DOPPLER_CONFIG:-dev_personal}" --)
  echo "upstream: ${doppler[*]} $SELF $*"
  INTENTS_DOPPLER_WRAPPED=1 exec "${doppler[@]}" "$SELF" "$@"
fi

# The bunker scripts read the bunker's error codes from its IDL. The playground's service takes the
# Privacy Rings flags, so the service builds with `private-bunker`. The playground's setup runs
# `bunker-setup` and places the ring program. A bunker script needs Kora, which takes minutes to
# build, so it builds only when it is missing.
build() {
  (cd "$INTENTS" && programs/build-sbf.sh)
  (cd "$INTENTS/programs" && cargo run -q -p sdp-intents-idl)
  node "$INTENTS/../packages/sdp-intents-verifier/build-wasm.mjs"
  node "$INTENTS/programs/tools/fetch-zolana.mjs"
  (cd "$INTENTS" && cargo build -q -p sdp-intents-cli -p sdp-intents-test-provider -p sdp-intents-local-wallet)
  (cd "$INTENTS" && cargo build -q -p sdp-intents-service --features private-bunker)
  (cd "$INTENTS" && cargo build -q -p sdp-intents-private-earn-spike --features private-earn --bin bunker-setup)
  (cd "$INTENTS" && INTENTS_TEST_VERIFIERS=1 programs/build-sbf.sh --manifest-path private-earn/Cargo.toml \
    --features test-private --sbf-out-dir target/local-test -- --locked)

  if [[ " ${scripts[*]} " == *" bunker"* && ! -x $KORA ]]; then
    node "$INTENTS/programs/tools/build-kora.mjs"
  fi
}

scripts=()
build_first=0
while [[ $# -gt 0 ]]; do
  case $1 in
    --build) build_first=1 ;;
    --doppler) ;;
    --) shift; break ;;
    *) scripts+=("$1") ;;
  esac
  shift
done
export E2E_FLAGS="$*"
[[ ${#scripts[@]} -eq 0 ]] && scripts=(run.mjs squads.mjs)
[[ $build_first == 1 ]] && build

if [[ " ${scripts[*]} " == *" bunker"* && ! -x $KORA ]]; then
  echo "no Kora at $KORA: run with --build, run node programs/tools/build-kora.mjs, or set E2E_KORA"
  exit 1
fi

if ! command -v pasta > /dev/null || ! command -v unshare > /dev/null; then
  echo "pasta or unshare is missing, so the scripts run one at a time on the host's ports"
  status=0
  for script in "${scripts[@]}"; do "$SELF" --inside "$script" "$LOGS/${script%.mjs}" || status=1; done
  exit "$status"
fi

mkdir -p "$LOGS" "$INTENTS/target/playground"
resolv="$LOGS/resolv.conf"
echo "nameserver 10.0.2.3" > "$resolv"

pids=()
for script in "${scripts[@]}"; do
  own_playground="$LOGS/${script%.mjs}-playground"
  rm -rf "$own_playground" && mkdir -p "$own_playground"
  pasta --config-net -t none -u none -T none -U none --dns-forward 10.0.2.3 --quiet -- \
    unshare --mount --pid --fork --kill-child \
    sh -c 'mount --bind "$1" /etc/resolv.conf && mount --bind "$5" "$6" && exec "$2" --inside "$3" "$4"' sh \
    "$resolv" "$SELF" "$script" "$LOGS/${script%.mjs}" "$own_playground" "$INTENTS/target/playground" &
  pids+=($!)
done

status=0
for pid in "${pids[@]}"; do wait "$pid" || status=1; done
exit "$status"
