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

The registry and the bunker name their cluster at build time. A build without `devnet` signs
texts that say `Network: Mainnet`, and its `publish` refuses every devnet implementation. Each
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
  --mount-path intents --workspace-path intents/programs --library-name registry \
  --base-image <the image in verified-build.sh> --arch v3 -- --features devnet
```

After each deploy, write the IDLs, so that Solana Explorer decodes the instructions. `devnet/idls.mjs`
builds the IDL of each Anchor program and writes it to the Program Metadata program. It skips a
program that devnet does not hold and an IDL that devnet holds already.

```sh
node devnet/idls.mjs --keypair <admin>
```

### Bunker layout

The bunker program reads only bunkers at create-key addresses. Devnet holds bunkers in the layout
before them, at `PDA["bunker", owner]`. The temporary migration instructions move each one. List
what each old bunker and its vault hold first:

```sh
node devnet/migrate-bunkers.mjs --doppler --dry-run
```

The dry run sends nothing. It lists each old bunker, its owner kind and scope, and its vault's SOL,
token accounts, stake accounts, authorities and Squads memberships. A token account that is frozen,
non-transferable, paused, or under a transfer fee or a transfer hook cannot move. The migration moves
only SOL and tokens, so the script lists the rest as stranded before it sends anything, and again at
the end.

After the deploy that adds the migration instructions, migrate every old bunker:

```sh
node devnet/migrate-bunkers.mjs --doppler --keypair <payer>
```

The payer pays every new account. Each old bunker gets a new create key, which the script discards.
The script closes an old bunker only when its old vault holds no token account. A second run
continues from each old header's step.

The admin intents publish under the registry organization `bunker`, whose authority is the bunker
program's upgrade authority. `devnet/organizations/bunker.json` pins that authority for the devnet
tree, and `apply` creates the organization with it. Ship's `plan` stops when the pin is not the
upgrade authority.

After a deploy, check the bunkers and the organization:

```sh
node devnet/check-bunkers.mjs --doppler
```

The script sends nothing. It fails on a `BunkerV2`, a bunker in the old layout, a `BunkerV1` that
does not parse, an old bunker whose entries permit an admin intent that its mode did not allow, a
`bunker` organization that is missing or has another authority than the upgrade authority, and a pin
that is not the upgrade authority. Ship's `bunkers` phase runs it. The first ship after the deploy
that adds the migration instructions skips that phase, as `README.md` says in "Ship".

### Registry wipe

The document header of sdp-intents@2 is version 2, so no document on devnet decodes under the new
code. `remove` cannot close them, because it reads the document. The registry admin closes every
index, version and buffer account with the temporary `close_document_account` instead. Only a
devnet build has that instruction. The config, the organizations and the label books stay, so no
bunker account and no "Vault <n>" label changes.

Run the steps from `intents/` on `main`, in this order:

1. Run the checks: `node scripts/ship.mjs --only check`.
2. Read the state: `node devnet/check-bunkers.mjs --doppler`, then
   `node devnet/wipe-registry.mjs --doppler --dry-run`. Read the counts of each kind.
3. Build the hosted images: `node scripts/host.mjs --only images`.
4. Deploy the programs: `node scripts/ship.mjs --only push,build,deploy`.
5. Wipe the registry:

   ```sh
   node devnet/wipe-registry.mjs --doppler --keypair ~/.config/solana/id-dev.json
   ```

6. Publish the heads again: `node scripts/ship.mjs --only publish`.
7. Check the bunkers, restart, and run the smoke suite: `node scripts/ship.mjs --only bunkers,restart,smoke`.
8. Deploy the hosted wallet and service: `node scripts/host.mjs --only service,wallet,registry,check`.

Do not run a plain `node scripts/ship.mjs` before step 5. Its `plan` phase stops on the old
documents.

The keypair must be the registry admin. The admin pays the fees and takes the rent. The script
saves a snapshot of the bunker accounts, the label books, the other kept registry accounts and the
vault balances to `target/devnet/wipe-before.json`, and another to `wipe-after.json`. It fails when
the two differ, or when an index, a version or a buffer remains. Each run lists the accounts again,
so a second run continues after a failure. A later deploy removes the instruction and the script.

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
node scripts/rpc.mjs devnet -- cargo run -p sdp-intents-cli -- init-registry --keypair <admin> --admin <admin>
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
from `intents/`:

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
