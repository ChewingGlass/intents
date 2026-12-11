# Devnet

The demo runs on devnet under the organization `chewing.glass`. The registry admin and every
upgrade authority is `devnvWJS2kS48VAT4HwMmwUpHHYxRpp7R7r9DMUMMkE`.

`devnet/programs.json` lists each program, its address and its build features, in deploy order.
`scripts/ship.mjs` checks each address against the program's `declare_id!`.

## RPC

Each script here reads the devnet RPC from `RPC_URL` and `RPC_KEY`, as the root README says. `--doppler`
or `DOPPLER=1` runs it under `doppler run` with the config `dev_personal`. `DOPPLER_CONFIG` names
another config, such as a later mainnet config with the same variable names. The scripts check the
RPC's genesis hash, so a mainnet `RPC_URL` stops a devnet script. `scripts/rpc.mjs` runs any other
command, such as the CLI, with the RPC in its environment.

```sh
node scripts/rpc.mjs devnet --doppler -- cargo run -p sdp-intents-cli -- plan --keypair <admin> --root target/devnet/definitions
```

## Programs

The registry and the bunker name their cluster at build time. The `devnet` feature adds
`chewing.glass` to the scope of a new bunker. The default mainnet build uses `bunker` and `solana.org`
and refuses publication of devnet implementations. Each
`*-builder` folder is a member of the programs workspace, so the loop below builds a new builder
with no change here.

Deploy only a verified build. The bytes of a `build-sbf.sh` build depend on the folder of the
repository, because cargo hashes the absolute path of each crate outside `programs/` into the crate
hash that names its symbols. `programs/verified-build.sh` builds the commit at HEAD with Solana
Verified Builds, in an image that builds at `/build`. Two builds of one commit give the same bytes
on any machine. It needs `solana-verify` and Docker or Podman.

```sh
cargo install solana-verify --version 0.5.2 --locked
cd programs
./verified-build.sh registry target/verified/devnet --features devnet
./verified-build.sh bunker target/verified/devnet --features devnet
for builder in *-builder; do ./verified-build.sh "${builder//-/_}" target/verified/devnet; done
solana program deploy target/verified/devnet/registry.so --program-id target/deploy/registry-keypair.json -u devnet
solana-verify get-program-hash -u devnet RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky
```

The last command prints the hash of the deployed program. It must equal the hash that
`verified-build.sh` printed.

### Verify record

After a deploy, the upgrade authority writes a verify record to the OtterSec Verify program
`verifycLy8mB96wd9wqq3WDXQwM4oU6r42Th37Db9fC`. The record names the repository, the commit and the
build arguments. `chewing.glass/bpf.program.upgrade` reads it and shows the repository and the
commit. Devnet holds the Verify program, so the record works there. The OtterSec remote service
checks only mainnet programs, so a devnet record has no remote check.

`verify-from-repo` clones the pushed commit, builds it again and compares the hash with the deployed
program. It asks before it writes the record. The build arguments must be the ones that
`verified-build.sh` uses. Podman needs a `docker` link to `podman` on the `PATH`.

```sh
solana-verify verify-from-repo -u devnet -k <admin> --program-id RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky \
  https://github.com/ChewingGlass/intents --commit-hash <commit> \
  --workspace-path programs --library-name registry \
  --base-image <the image in verified-build.sh> --arch v3 -- --features devnet
```

After each deploy, write the IDLs, so that Solana Explorer decodes the instructions. `devnet/idls.mjs`
builds the IDL of each Anchor program and writes it to the Program Metadata program. It skips a
program that devnet does not hold and an IDL that devnet holds already.

```sh
node devnet/idls.mjs --keypair <admin>
```

### Pauses

The bunker program's pause is created once, after the deploy that adds it. Until it exists, every
bunker execute fails. The keypair must be the bunker program's upgrade authority. The script skips
the account when it exists. The registry's definition pause authority is in the registry config,
which `sdp-intents init-registry --pause-authority` creates:

```sh
node devnet/initialize-pauses.mjs --doppler --keypair ~/.config/solana/id-dev.json
```

### Bunker organization

The admin intents publish under the registry organization `bunker`, whose authority is the bunker
program's upgrade authority. `devnet/organizations/bunker.json` pins that authority for the devnet
tree, and `apply` creates the organization with it. Ship's `plan` stops when the pin is not the
upgrade authority.

After a deploy, check the bunkers and the organization:

```sh
node devnet/check-bunkers.mjs --doppler
```

The script sends nothing. It fails on a `BunkerV1` that does not parse, a `bunker` organization
that is missing or has another authority than the upgrade authority, and a pin that is not the
upgrade authority. Ship's `bunkers` phase runs it.

### Bunker monitoring

`monitor-bunkers.mjs` reads finalized Bunker transactions and a service history canary. It sends
no transactions and requires no signing key. Run it with the most recent signature from a completed
poll and an operator-reviewed devnet canary fixture.

```sh
node devnet/monitor-bunkers.mjs --after <finalized-bunker-signature> --canary <fixture.json>
```

The fixture has four string fields. `vault` and `signature` identify a finalized SOL debit from
a dedicated devnet canary vault. `lamports` gives the expected net debit in base units.
`messageSha256` is the lowercase SHA-256 digest of the expected, UTF-8 encoded intent text.
`before` is an optional, later signature for that vault to keep the fixture in the service's
history page. The canary compares the independent RPC debit, the service's debit and the text digest.

The script emits one JSON line per net SOL or token debit in a Bunker execution. It also emits
owner proposals, acceptances, cancellations and config authority changes in top-level and inner
instructions. Debit amounts use lamports or token base units. Feed these events to the configured
per-asset thresholds and authorization watchlist. The production indexer must monitor delegated
spending and changes outside Bunker execution.

Persist `bunker-checkpoint` after accepting all preceding chain events. Deduplicate events by
transaction signature and event fields if a run retries. The script stops cursor advancement when
the RPC has stale or incomplete history. A failed canary exits with an error and does not erase the
chain checkpoint. Alert on failures and missing runs. Mainnet launch requires a scheduled devnet
soak, alert delivery tests, and live authorization canaries in addition to this history fixture.

## Definitions

`devnet/definitions.mjs` writes `target/devnet/definitions` from the organizations `chewing.glass`
and `bunker` in `definitions`. It keeps only what the chain can run. An organization's
`organization.json` takes the keys of `devnet/organizations/<name>.json`. A labels list keeps its
entries that devnet holds, after the entries of the same list in `devnet/labels`, such as devnet's
USDC mint in place of mainnet's. A remote recipe stays only when `devnet/endpoints.json` names its
implementation, and its URL then names the hosted service, `https://bunker.chewing.glass/api`.
The generator replaces an existing output only when its files match its generation manifest.
Use a new output directory for a tree from an older generator or for one with local edits.

```sh
node devnet/definitions.mjs
cargo run -p sdp-intents-cli -- lint --root target/devnet/definitions
node scripts/rpc.mjs devnet -- cargo run -p sdp-intents-cli -- init-registry --keypair <admin> --admin <admin> --pause-authority <pause multisig>
node scripts/rpc.mjs devnet -- cargo run -p sdp-intents-cli -- apply --keypair <admin> --root target/devnet/definitions
```

`apply` resumes from the registry's state. Run it again after a failed step.

## Service

`devnet/start.mjs` starts Kora on port 18093 and the service on `127.0.0.1:8790`, in the foreground.
`KORA_DIR` holds the fee payer `fee-payer.json` and the relay's `api-key`, and defaults to
`target/devnet/kora`. `KORA_BIN` defaults to `target/kora-bin/kora`, which `programs/tools/build-kora.mjs`
builds. `BUNKER_SPONSOR_OWNERS` and `BUNKER_SPONSOR_BUDGET` name the sponsored bunker registrations.
`BUNKER_SPONSOR_OWNERS=any` gives each owner one sponsored registration, and the service allows it only on devnet.
An ML-DSA-44 owner also gets one sponsored key registration (`POST /v1/owner-keys`). Its key account
costs about 0.153 SOL of rent, which does not come back, so the budget covers about six such owners
for each SOL.
Each of these comes from the environment or from `devnet/.env.local`, which git ignores. The logs in `target/devnet` show `<redacted>` in place of the RPC.

```sh
KORA_DIR=<folder with fee-payer.json> node devnet/start.mjs --doppler
```

The container reads the RPC from `INTENTS_RPC`:

```sh
podman build -f crates/service/Dockerfile -t sdp-intents-service .
podman run --rm -p 127.0.0.1:8080:8080 -e INTENTS_RPC=https://api.devnet.solana.com sdp-intents-service
```

## ML-DSA-44 owner end to end

`e2e/devnet-ml-dsa-44.mjs` runs an ML-DSA-44 owner against the service of `devnet/start.mjs`. It
derives the key from the BIP39 test mnemonic with `@sdp/owner-keys`, so each run uses the owner
`7TQcnSriJbDeKZJcHMBxjPi34fREWwqkxxoLnhrKTd9f`. Anyone can sign for that key, so it is for tests only.
The script registers the key through `POST /v1/owner-keys`, opens the bunker with the owner's
signature of the open text, and funds the vault from `--funder`. Then the vault sends 100,000
lamports back to the funder in one relayed execute that the ML-DSA-44 key signs. It prints the
signature of each transaction.

The service must sponsor the owner, with `BUNKER_SPONSOR_OWNERS=any` or with the owner above, and a
budget of at least 0.16 SOL. Kora pays about 0.153 SOL of key account rent, which does not come
back. The funder sends 0.00111 SOL to the vault. `solana` must be on the `PATH`. Run the script
from the repository root:

```sh
node e2e/devnet-ml-dsa-44.mjs --funder <keypair> --doppler
```

`--service` names another service than `http://127.0.0.1:8790`. A second run finds the key account
and the bunker, and sends again.

## Hosted wallet

`scripts/host.mjs` deploys the bunker wallet to `bunker.chewing.glass` and the registry explorer to
`registry.chewing.glass`. The service and a Kora container run in one Cloud Run instance
(`crates/service/cloud-run.yaml`), and both pages run on Cloudflare Pages. Each run first refuses a GCP project or billing account that an organization
holds. The script header lists the phases and the variables that name other targets.

```sh
node scripts/host.mjs --dry-run
node scripts/host.mjs
node scripts/host.mjs --only images,service
```

It needs `gcloud` with the configuration `personal`, `podman`, a wrangler login, and a Doppler
service token for the config `dev_cloud` at the scope `~/.config/intents-deploy`. The config holds
`RPC_URL`, `RPC_KEY`, `KORA_API_KEY` and `KORA_FEE_PAYER_PRIVATE_KEY`. The secrets phase copies
them to Secret Manager, and only the runtime account `bunker-runtime` reads them. Fund the fee
payer `KORA_FEE_PAYER_ADDRESS` with devnet SOL. Any caller can spend it on a bunker open.
