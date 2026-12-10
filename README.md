# Intents

Intents describe a Solana transaction as an interface and an implementation that a registry onchain
holds. A wallet shows the signer a message that the transaction proves, and the transaction checks
itself onchain against the registry.

This repository contains the registry compiler, planner, verifier, clients, and local development
tools. The protocol design is in [DESIGN.md](packages/sdp-intents/DESIGN.md).

| Path | What it holds |
| :-- | :-- |
| `crates/` | The Rust workspace: the spec, the planner, the service, and the CLI |
| `programs/` | The programs, in their own Cargo workspace |
| `definitions/` | The interfaces and implementations that the registry publishes |
| `apps/intents-playground/` | A local explorer for the registry |
| `packages/sdp-intents-verifier/` | The transaction verifier for TypeScript, built from the Rust verifier |
| `packages/sdp-intents/DESIGN.md` | The design |

The sections below show how to build and test. `devnet/README.md` shows the devnet deployment.

## RPC

The devnet scripts, the service and the CLI read `RPC_URL`. `RPC_KEY`, when it is set, attaches to
`RPC_URL` as its `api-key` query, unless the URL holds one. Exported variables win over `.env.local` at
the repository root. Without `RPC_URL`, devnet uses its public RPC, and mainnet stops.

- With Doppler, `doppler setup` reads `doppler.yaml`: the project `intents` and the devnet config
  `dev_personal`. A Doppler token applies only to its folder and the subfolders. A token scoped to
  `~/source/intents-worktrees` covers every worktree. Elsewhere, set `DOPPLER_SCOPE` to the token's folder.
- Without Doppler, export `RPC_URL` and `RPC_KEY`, or write them to `.env.local`, which git ignores.

```sh
node devnet/start.mjs --doppler
```

## Package organization

| Package | Source boundaries |
| :-- | :-- |
| `compiler` | Interface reading and writing use separate modules. Implementation assembly and validation share a `Build` context. |
| `planner` | Segment construction, simulation, and result checks are separate. Verification separates decoding, flows, messages, and transactions. |
| `message` | Wire messages, lookup tables, budgets, conversions, signed transactions, and landed keys are separate. |
| `client` | RPC orchestration, prepared plans, errors, signing, remote calls, and verification are separate. |
| `chain` | RPC operations and follower operations are separate. Only the follower can subscribe, pin, or list accounts. |
| `privacy-rings` | Connections, assets, balances, statements, wallets, prepared spends, and spend construction are separate. |
| `squads` | Address derivation, state readers, instructions, and vault transactions are separate. |
| `cli` | `commands/` holds command handlers. `definitions/` reads files. `publishing/` plans registry changes by subject. |
| `local-wallet` | `controllers/` declares routes. `requests/` parses HTTP data. `services/` signs, builds spends, and manages ring assets. |
| `test-provider` | Controllers extract typed deposits and formats. The provider builds and signs transactions. |
| `verifier-wasm` | `abi.rs` owns exported functions and memory. `verification.rs` runs verification steps. |
| `program-testing` | Documents, preparation, fixtures, simulation, verification, sending, and landed outputs are separate. |
| `bunker-text` | Public lifetime policy and private ring text share canonical rendering. View size assertions cover both pointer widths. |
| `service` | See the [service source guide](crates/service/README.md). |

The other packages already separate their subjects or contain one small subject:
`builder`, `bunker-proof`, `bunker-wire`, `check-call`, `engine`, `guards`, `inner-intent`,
`private-earn-spike`, `prover-wasm`, `registry-client`, `render`, and `spec`.
The binary readers retain their existing views and allocation rules.

The [TypeScript verifier](packages/sdp-intents-verifier/README.md) separates public types, verification,
WebAssembly memory, binary encoding, RPC, and response parsing.

## Compatibility and request boundaries

Public Rust names remain available at their existing paths. The TypeScript package retains its existing public entry point.
The Biome export rule excludes that one entry point because existing consumers use its named exports.

Local wallet and provider controllers use Serde contracts. Address, integer, signature, and byte parsing occurs at entry.
Public wallet methods that accept JSON remain adapters to the typed operations.
Malformed HTTP field types return structured `400` errors. Valid request and response formats remain the same.
The compiler retains its JSON reader because diagnostics require source locations and JSON pointers.

The TypeScript verifier parses unknown RPC and WebAssembly responses before it returns typed values.
Malformed responses fail with `VerifyError`. Runtime guards replace assertions about untrusted JSON.
RPC batching remains 100 addresses per request. The source organization adds no RPC calls or account reads.

The wallet-policy view has different native sizes on 32-bit and 64-bit targets.
Both sizes are pinned. Its 48-byte account format remains the same.

## Intent endpoints

The registry has three intent endpoints. `begin_intent` checks the instructions that follow it in
the transaction. `begin_inner_intent` checks instructions that a program passes as data and runs by
CPI. `end_intent` evaluates the guards after the span and closes the scratch account to its payer.

A begin call creates the intent scratch account at the registry PDA of `"intent_scratch"` and the
fee payer, or at a new account that signs. It refuses a scratch account that a begin call of the
same slot wrote, and closes one from an earlier slot to its recorded payer. The account holds the
guards, and for `begin_inner_intent` also the intent's part of the text (`spec::scratch`).

The registry verifies no signature. The bunker reads the text from the scratch account that it
passed to `begin_inner_intent`, adds its suffix, and verifies the owner's signature by the owner kind
in its state. Its one `execute` takes an optional relay fee. `open` verifies the owner's signature
of an open text that names the bunker, the vault and the network (`bunker_open_text`), by the kind
in its args. The bunker is at the address of a one-time create key, so the signature is what binds
the owner to the bunker and to the owner's key account.

An ML-DSA-44 signature is 2,420 bytes, so a large execute and its signature can exceed the 4,096
bytes of a v1 transaction. `check-call` measures the signed transaction, and when it does not fit,
the fee payer first writes the signature to its signature buffer for the bunker
(`write_signature_buffer`). The execute then names the buffer in place of the signature, reads it,
and closes it to the fee payer. Only the writer can use or close its buffer, so a buffer gives no
other account any power. The buffer path is in `programs/bunker/src/signature_source.rs`,
`instructions/signature_buffer.rs` and `check-call`'s `bunker/signature_buffer.rs`.

The planner and `check-call` write only these endpoints. History also reads the registry's earlier
calls (`LEGACY_REGISTRY_CALLS` in the planner), because a landed transaction does not change.

## Checks

Run the Rust checks from the repository root:

```sh
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

Run the program checks from `programs/`:

```sh
cargo test -p registry -p bunker
cargo clippy -p sdp-intents-program-testing --all-targets --all-features -- -D warnings
```

The Kani harnesses of the registry's stored-check compare and the bunker's signature check run in
under a minute. They need Kani 0.68 (`cargo install --locked kani-verifier@0.68.0 && cargo kani setup`):

```sh
cargo kani -p registry -Z stubbing
cargo kani -p bunker -Z stubbing
```

Run the end-to-end scripts from the repository root. The command starts a new surfnet that forks
mainnet for each script, places the programs, runs the script, and stops everything. With `pasta`
and `unshare`, each script runs in its own network namespace, so the scripts run at the same time
and use no port on the host. The scripts need the Solana 4.3 CLI on the `PATH`, and `--build`
builds first.

```sh
e2e/run-all.sh --build                       # run.mjs and squads.mjs, also `pnpm e2e` from the root
e2e/run-all.sh run.mjs -- --only=kamino      # one flow of run.mjs
E2E_PROFILE=1 e2e/run-all.sh                 # each check's time, and a summary
```

The logs go to `target/e2e-logs/<script>/`. Each run reads the mainnet accounts that the last run
cloned in a few batched calls, from the list in `target/e2e-cache`.

The surfnet forks mainnet through the proxy `e2e/datasource.mjs`. The proxy uses `E2E_UPSTREAM`
when it is set. Else it uses `MAINNET_RPC_URL` with `RPC_KEY` as its `api-key` query. Else it uses
the public mainnet RPC. Only the proxy gets these variables, and its logs redact the URL and the key.

With Doppler, the project `intents` and the config `dev_personal` hold `MAINNET_RPC_URL` and `RPC_KEY`:

```sh
e2e/run-all.sh --doppler                     # or DOPPLER=1 e2e/run-all.sh
e2e/run-all.sh --doppler -- --skip=ondo      # with flags for the scripts
```

Without Doppler, the variables come from the environment or `.env.local`, else the public RPC:

```sh
e2e/run-all.sh                               # MAINNET_RPC_URL and RPC_KEY, else the public RPC
E2E_UPSTREAM=<mainnet rpc> e2e/run-all.sh    # another mainnet RPC, used as it is
```

`e2e/bunker-private.mjs` also needs the WebAssembly prover and the bunker circuits' proving keys.
`--build` makes neither. Install the `wasm32-unknown-unknown` target, the `wasm-bindgen` CLI at the
version that `Cargo.lock` pins for `wasm-bindgen` (`cargo install --locked wasm-bindgen-cli
--version 0.2.130`), and the `xark` CLI (`cargo install --locked xark-cli --version =0.4.0`). Then run
`just build-prover` and `just bunker-keys`.

Run the TypeScript checks from the repository root:

```sh
pnpm --filter @sdp/intents-verifier build:wasm
pnpm --filter @sdp/intents-verifier typecheck
pnpm --filter @sdp/intents-verifier lint
pnpm --filter @sdp/intents-verifier test
```

## Ship

One command checks `main`, pushes it, and brings devnet to it. Run it from the repository root on
`main`:

```sh
node scripts/ship.mjs                        # every phase
node scripts/ship.mjs --dry-run              # what each phase would do; it reads devnet and changes nothing
node scripts/ship.mjs --changed              # only the checks that the diff against origin/main touches
node scripts/ship.mjs --skip check,smoke     # or --only build,deploy
```

| Phase | What it does |
| :-- | :-- |
| `check` | Format, Clippy and tests of both Cargo workspaces, the definitions lint, and each TypeScript package's typecheck, Biome and tests, in parallel. It stops at the first failure and prints its log. |
| `push` | Fast-forwards `origin/main`. It refuses another branch, changes to tracked files, and a commit whose `%G?` is not `G`. |
| `build` | Verified builds of the programs in `devnet/programs.json` whose inputs changed, cached in `target/ship-cache`. |
| `deploy` | Upgrades each program whose devnet hash differs, in the order of `devnet/programs.json`, and checks the hash again. Then it closes leftover buffers and writes each changed IDL. |
| `plan` | Writes the devnet definitions to a new folder and plans the registry steps that they need. It stops ship on a publish that the registry refuses, and when the tree pins another authority for the organization `bunker` than the bunker program's upgrade authority. |
| `publish` | Applies only the steps that `plan` lists. The first publish creates the organization `bunker` with the authority that `devnet/organizations/bunker.json` pins. |
| `bunkers` | Runs `devnet/check-bunkers.mjs`, which sends nothing. It fails on a bunker in the old layout, and on a `bunker` organization that is missing or has another authority than the upgrade authority. |
| `restart` | Rebuilds the verifier module and the service, then restarts Kora, the service and the wallet and playground Vites. |
| `smoke` | The wallet's smoke suite, `apps/wallet/README.md`, "Smoke suite". |

`--jobs <n>` sets how many checks or builds run at once (default 4). `--keypair` names the upgrade
authority (default `~/.config/solana/id-dev.json`, or `SHIP_KEYPAIR`). It also signs each registry
step. An organization that `publish` creates gets it as authority, unless the tree pins another one.

The `bunkers` phase fails while devnet holds a bunker in the old layout. The first ship after the
deploy that adds the migration instructions skips it, and the migration runs after the deploy
(`devnet/README.md`, "Bunker layout"):

```sh
node scripts/ship.mjs --skip bunkers
node devnet/migrate-bunkers.mjs --doppler --keypair <payer>
node scripts/ship.mjs --only bunkers
```

Ship needs the Solana 4.3.2 release (`SHIP_SOLANA_BIN` names another folder of it), `solana-verify`
0.5.2 with Podman or Docker, and the Doppler CLI with access to the project `intents`. The phases that
read devnet run under `doppler run` with the config `dev_personal`. Without Doppler, ship stops. It
never uses public devnet. Machine settings, such as `KORA_DIR` and the sponsored owners, go in
`devnet/.env.local` (see `devnet/local-config.mjs`). Logs go to `target/ship-logs`.

This is a prototype. Its programs are not audited.
