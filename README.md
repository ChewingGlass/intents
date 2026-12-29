# Intents

Intents describe a Solana transaction as an interface and an implementation that a registry onchain
holds. A wallet shows the signer a message that the transaction proves, and the transaction checks
itself onchain against the registry.

This repository contains the registry compiler, planner, verifier, clients, and local development
tools. The protocol design is in [DESIGN.md](packages/intents/DESIGN.md).

| Path | What it holds |
| :-- | :-- |
| `crates/core/` | The onchain libraries that the core programs link: the spec, the engine, the guards, the renderer, and the Vector text |
| `crates/sdk/` | The offchain libraries: the compiler, the planner, the client, and the verifier |
| `crates/builders/`, `crates/testing/` | The offchain code of one protocol, and the test harnesses |
| `tooling/` | The service, the CLI, the chain cache, and the playground's local wallet |
| `programs/core/` | The registry, the scope guard, and the Vector text verifiers |
| `programs/builders/`, `programs/testing/` | The builder program of each protocol, and the test programs |
| `definitions/` | The interfaces and implementations that the registry publishes. Each organization's README says which folders a person edits |
| `apps/intents-playground/` | A local explorer for the registry |
| `packages/intents-verifier/` | The transaction verifier for TypeScript, built from the Rust verifier |
| `packages/intents/DESIGN.md` | The design |
| `experiments/` | Code outside the protocol, in workspaces of its own (see its README) |

`programs/` is a Cargo workspace of its own. It also holds `crates/core/accounts`, `crates/core/builder`,
and `crates/testing/program-testing`. The
root Cargo workspace holds the other crates and `tooling/`. The audit scope is
`programs/core/`, `crates/core/`, and the verifier: `crates/sdk/verifier-wasm` and the code that
it links.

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
| `planner` | Segment construction, simulation, and result checks are separate. Verification separates decoding, messages, and transactions. |
| `message` | Wire messages, lookup tables, budgets, conversions, signed transactions, and landed keys are separate. |
| `client` | RPC orchestration, prepared plans, errors, signing, remote calls, and verification are separate. |
| `chain` | RPC operations and follower operations are separate. Only the follower can subscribe, pin, or list accounts. |
| `privacy-rings` | Connections, assets, balances, statements, wallets, prepared spends, and spend construction are separate. |
| `squads` | Address derivation, state readers, instructions, and vault transactions are separate. |
| `cli` | `commands/` holds command handlers. `definitions/` reads files. `publishing/` plans registry changes by subject. |
| `local-wallet` | `controllers/` declares routes. `requests/` parses HTTP data. `services/` signs, builds spends, and manages ring assets. |
| `test-provider` | Controllers extract typed deposits and formats. The provider builds and signs transactions. |
| `verifier-wasm` | `abi.rs` owns exported functions and memory. `verification.rs` runs verification steps. |
| `program-testing` | Documents, preparation, fixtures, simulation, verification, sending, and measured outputs are separate. |
| `vector-text` | The transaction shape, the calls, the Vector accounts, the message age, the scope rules and the Vector text are separate. The verifiers read bytes through it and call no program from it. |
| `service` | See the [service source guide](tooling/service/README.md). |

The other packages already separate their subjects or contain one small subject:
`builder`, `check-call`, `engine`, `guards`,
`registry-client`, `render`, and `spec`.
The binary readers retain their existing views and allocation rules.

The [TypeScript verifier](packages/intents-verifier/README.md) separates public types, verification,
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

`execute` builds the instructions of each step and runs them by CPI. It keeps the guards of a step in
memory and evaluates them after the step. `check_render_v1` and `check_direct_v1` serve a program that
authorizes text: they render the text of the calls and compare it with the stated text. The first one
takes an `execute`, and the second one takes the calls of a direct op.

The registry verifies no signature. A text verifier (`programs/core/text-ed25519`,
`programs/core/text-mldsa44`) calls one of the two checks, adds the network and nonce lines, and verifies
the owner's signature.

An ML-DSA-44 signature is 2,420 bytes, so a transaction and its signature can exceed the 4,096 bytes of
a v1 transaction. When it does not fit, a writer first
puts the signature in a signature buffer of `text-mldsa44` (`write_signature_buffer`), and `Verify` reads
the buffer. A separate transaction closes it (`close_signature_buffer`). Only the writer can change or
close its buffer, so a buffer gives no other account any power.

## Checks

Run the Rust checks from the repository root:

```sh
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

Run the program checks from `programs/`:

```sh
cargo test -p registry -p bunker
cargo clippy -p intents-program-testing --all-targets --all-features -- -D warnings
```

The Kani harnesses cover the renderer, the registry's stored-check compare, and the bunker's
authority property. CI runs them in the `kani` job. They need Kani 0.68
(`cargo install --locked kani-verifier@0.68.0 && cargo kani setup`):

```sh
cargo kani -p intents-render
(cd programs && cargo kani -p registry -Z stubbing)
(cd programs && cargo kani -p bunker -Z stubbing)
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

Run the TypeScript checks from the repository root:

```sh
pnpm --filter @intents/verifier build:wasm
pnpm --filter @intents/verifier typecheck
pnpm --filter @intents/verifier lint
pnpm --filter @intents/verifier test
```

## Ship

One command checks `main`, pushes it, and brings devnet to it. Run it from the repository root on
`main`:

```sh
node scripts/ship.mjs                        # every phase
node scripts/ship.mjs --dry-run              # what each phase would do; it reads devnet and changes nothing
node scripts/ship.mjs --changed              # only the checks that the diff against origin/main touches
node scripts/ship.mjs --skip check           # or --only build,deploy
```

| Phase | What it does |
| :-- | :-- |
| `check` | Format, Clippy and tests of both Cargo workspaces, the definitions lint, the check of the vendored IDLs, and each TypeScript package's typecheck, Biome and tests, in parallel. It stops at the first failure and prints its log. |
| `push` | Fast-forwards `origin/main`. It refuses another branch, changes to tracked files, and a commit whose `%G?` is not `G`. |
| `build` | Verified builds of the programs in `devnet/programs.json` whose inputs changed, cached in `target/ship-cache`. |
| `deploy` | Upgrades each program whose devnet hash differs, in the order of `devnet/programs.json`, and checks the hash again. Then it closes leftover buffers and writes each changed IDL. |
| `plan` | Writes the devnet definitions to a new folder and plans the registry steps that they need. It stops ship on a publish that the registry refuses. |
| `publish` | Applies only the steps that `plan` lists. |
| `restart` | Rebuilds the verifier module and the service, then restarts Kora, the service and the wallet and playground Vites. |

`--jobs <n>` sets how many checks or builds run at once (default 4). `--keypair` names the upgrade
authority (default `~/.config/solana/id-dev.json`, or `SHIP_KEYPAIR`). It also signs each registry
step. An organization that `publish` creates gets it as authority, unless the tree pins another one.

Ship needs the Solana 4.3.2 release (`SHIP_SOLANA_BIN` names another folder of it), `solana-verify`
0.5.2 with Podman or Docker, and the Doppler CLI with access to the project `intents`. The phases that
read devnet run under `doppler run` with the config `dev_personal`. Without Doppler, ship stops. It
never uses public devnet. Machine settings, such as `KORA_DIR`, go in
`devnet/.env.local` (see `devnet/local-config.mjs`). Logs go to `target/ship-logs`.

This is a prototype. Its programs are not audited.
