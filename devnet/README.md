# Devnet

The demo runs on devnet under two organizations: `solana.org` holds the core definitions, and
`chewing.glass` holds the integrations of protocols (`packages/intents/DESIGN.md`, 4.23). The
registry admin, every upgrade authority, and the authority of both organizations is
`devnvWJS2kS48VAT4HwMmwUpHHYxRpp7R7r9DMUMMkE`.

`devnet/programs.json` lists each program, its address and its build features, in deploy order.
`scripts/ship.mjs` checks each address against the program's `declare_id!`.

## RPC

Each script here reads the devnet RPC from `RPC_URL` and `RPC_KEY`, as the root README says. `--doppler`
or `DOPPLER=1` runs it under `doppler run` with the config `dev_personal`. `DOPPLER_CONFIG` names
another config, such as a later mainnet config with the same variable names. The scripts check the
RPC's genesis hash, so a mainnet `RPC_URL` stops a devnet script. `scripts/rpc.mjs` runs any other
command, such as the CLI, with the RPC in its environment.

```sh
node scripts/rpc.mjs devnet --doppler -- cargo run -p intents-cli -- plan --keypair <admin> --root target/devnet/definitions
```

## Programs

The registry and the Vector text verifiers name their cluster at build time. The default mainnet
build refuses publication of devnet implementations. Each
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
for builder in *-builder; do ./verified-build.sh "${builder//-/_}" target/verified/devnet; done
solana program deploy target/verified/devnet/registry.so --program-id target/deploy/registry-keypair.json -u devnet
solana-verify get-program-hash -u devnet RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky
```

The last command prints the hash of the deployed program. It must equal the hash that
`verified-build.sh` printed.

### Scope guard accounts

The scope guard stores its config and its counter as spec documents, with new discriminators. It
cannot load an account in the layout before them (`ConfigV1`, `CounterV1`), and nothing migrates or
closes one. A bunker whose scope names such a config could not run `scope.removeGuard`, because
that text runs through the guard's hooks. So wipe devnet's guard accounts before the first deploy of
this guard. The ship deploy counts them with `getProgramAccounts` and refuses while one exists.

### Verify record

After a deploy, the upgrade authority writes a verify record to the OtterSec Verify program
`verifycLy8mB96wd9wqq3WDXQwM4oU6r42Th37Db9fC`. The record names the repository, the commit and the
build arguments. `solana.org/bpf.program.upgrade` reads it and shows the repository and the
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

### Vector programs

The Vector wallets run on these devnet programs. A Vector account holds its owner's key, and the
owner signs the text that the registry renders for an intent.

| Program | Address |
| --- | --- |
| Vector core | `AoigpuRz2TBSP2jPUPTWvxsdY9i5DMqM1GhB3vyrSWPU` |
| `text_ed25519` | `3ugByV8AwyDqogygjeoizisxANiNqexbnws2zBzSjjUM` |
| `text_mldsa44` | `AQyBAuaRS9XeuedCB4Eqj7ZJVij3sM58RFwow5boKUTa` |
| `scope_guard` | `3tjNFiqSj6MxhKw7vPn8hxkj6z5y4R2VvrfTNpMi42Tm` |

`devnet/definitions.mjs` maps the mainnet address of the Vector core to the devnet address in the
definitions tree. `e2e/vector.mjs` creates an open wallet and a scoped wallet on devnet, and sends
SOL from each. The funder pays for everything. A run uses new keys, so each run creates new
wallets:

```sh
node e2e/vector.mjs --funder <keypair> --service <url> --doppler
```

### Pauses

Each text verifier has a pause account. The verifier's upgrade authority creates it once, and until
it exists every Vector execute fails. Run this script before you finalize a verifier. A finalized
program has no upgrade authority, so nothing can create its pause account later. The script skips an
account that exists. Pass the multisig vault as `--pause-admin`. Omit `--pause-authority` to use the
upgrade authority as the initial pause authority.

The pause admin deploy changes the account layout of the registry config. Close and recreate the
devnet registry config after the deploy. The programs have no instruction to close it.

```sh
node devnet/initialize-pauses.mjs --doppler --keypair ~/.config/solana/id-dev.json --pause-admin <multisig-vault>
```

## Definitions

`devnet/definitions.mjs` writes `target/devnet/definitions` from the organizations that its
`ORGANIZATIONS` names, `solana.org` and `chewing.glass`, in `definitions`. Another organization of
the tree, such as `ore.com`, stays out until that list names it. The script keeps only what the
chain can run. An organization's `organization.json` takes the keys of
`devnet/organizations/<name>.json`, when that file exists. Without either file, `apply` gives the
organization the key that runs it. A labels list keeps its entries that devnet holds, after the
entries of the same list in `devnet/labels/<organization>/<list>.json`, such as devnet's USDC mint
in place of mainnet's. Each `retired.json` goes into the tree, without a replacement that the tree
leaves out, so `apply` deprecates the old copies that devnet holds. A remote recipe stays only when `devnet/endpoints.json` names its
implementation, and its URL then names the hosted service, `https://bunker.chewing.glass/api`.
The generator replaces an existing output only when its files match its generation manifest.
Use a new output directory for a tree from an older generator or for one with local edits.

```sh
node devnet/definitions.mjs
cargo run -p intents-cli -- lint --root target/devnet/definitions
node scripts/rpc.mjs devnet -- cargo run -p intents-cli -- init-registry --keypair <upgrade-authority> --admin <admin> --pause-authority <pause-key> --pause-admin <multisig-vault>
node scripts/rpc.mjs devnet -- cargo run -p intents-cli -- apply --keypair <admin> --root target/devnet/definitions
```

`apply` resumes from the registry's state. Run it again after a failed step.
Explicitly unapprove `chewing.glass/intents.registry.setDefinitionPauseAuthority@1.0.0` on any
registry that approved it. The new pause admin signs version 2.0.0.

The registry links an implementation index to the interface of its first version. An implementation
that stays in `chewing.glass`, such as `chewing.glass/kamino.vault.deposit`, now implements an
interface of `solana.org`, so the registry refuses its new version under its old index. `plan`
refuses it before any transaction. A publish on top of a registry that holds the old copies needs
new names for those implementations, or fresh registry state.

## Service

`devnet/start.mjs` starts Kora on port 18093 and the service on `127.0.0.1:8790`, in the foreground.
`KORA_DIR` holds the fee payer `fee-payer.json` and the relay's `api-key`, and defaults to
`target/devnet/kora`. `KORA_BIN` defaults to `target/kora-bin/kora`, which `programs/tools/build-kora.mjs`
builds. Each of these comes from the environment or from `devnet/.env.local`, which git ignores. The logs in `target/devnet` show `<redacted>` in place of the RPC.

```sh
KORA_DIR=<folder with fee-payer.json> node devnet/start.mjs --doppler
```

The service states the profiles of both organizations from `devnet/organization-profiles.json`
(`--organization-profiles`), because devnet's organizations host no profile of their own. Such a
profile is marked as from the service.

The container reads the RPC from `INTENTS_RPC`:

```sh
podman build -f tooling/service/Dockerfile -t intents-service .
podman run --rm -p 127.0.0.1:8080:8080 -e INTENTS_RPC=https://api.devnet.solana.com intents-service
```

## Hosted wallet

`scripts/host.mjs` deploys the wallet to `bunker.chewing.glass` and the registry explorer to
`registry.chewing.glass`. The service and a Kora container run in one Cloud Run instance
(`tooling/service/cloud-run.yaml`), and both pages run on Cloudflare Pages. Each run first refuses a GCP project or billing account that an organization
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
payer `KORA_FEE_PAYER_ADDRESS` with devnet SOL. Any caller can spend it through the relay.
