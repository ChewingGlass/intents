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
# is sent. The scripts need the Solana CLI on the PATH.
#
# The surfnet forks mainnet through the datasource proxy. The proxy reads its upstream from
# E2E_UPSTREAM, else from MAINNET_RPC_URL with RPC_KEY, else it uses the public mainnet RPC. Only
# the proxy gets these variables, in its environment.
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

healthy() {
  curl -s -m 2 "$RPC" -H 'content-type: application/json' -d '{"jsonrpc":"2.0","id":1,"method":"getHealth"}' | grep -q ok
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

build() {
  (cd "$INTENTS" && programs/build-sbf.sh)
  node "$INTENTS/../packages/sdp-intents-verifier/build-wasm.mjs"
  node "$INTENTS/programs/tools/fetch-zolana.mjs"
  (cd "$INTENTS" && cargo build -q -p sdp-intents-cli -p sdp-intents-service -p sdp-intents-test-provider -p sdp-intents-local-wallet)
}

command -v solana > /dev/null || { echo "the Solana CLI is not on the PATH"; exit 1; }

scripts=()
while [[ $# -gt 0 ]]; do
  case $1 in
    --build) build ;;
    --doppler) ;;
    --) shift; break ;;
    *) scripts+=("$1") ;;
  esac
  shift
done
export E2E_FLAGS="$*"
[[ ${#scripts[@]} -eq 0 ]] && scripts=(run.mjs squads.mjs)

if ! command -v pasta > /dev/null || ! command -v unshare > /dev/null; then
  echo "pasta or unshare is missing, so the scripts run one at a time on the host's ports"
  status=0
  for script in "${scripts[@]}"; do "$SELF" --inside "$script" "$LOGS/${script%.mjs}" || status=1; done
  exit "$status"
fi

mkdir -p "$LOGS"
resolv="$LOGS/resolv.conf"
echo "nameserver 10.0.2.3" > "$resolv"

pids=()
for script in "${scripts[@]}"; do
  pasta --config-net -t none -u none -T none -U none --dns-forward 10.0.2.3 --quiet -- \
    unshare --mount --pid --fork --kill-child \
    sh -c 'mount --bind "$1" /etc/resolv.conf && exec "$2" --inside "$3" "$4"' sh \
    "$resolv" "$SELF" "$script" "$LOGS/${script%.mjs}" &
  pids+=($!)
done

status=0
for pid in "${pids[@]}"; do wait "$pid" || status=1; done
exit "$status"
