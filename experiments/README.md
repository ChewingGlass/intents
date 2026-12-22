# Experiments

An experiment is code that is not part of the protocol, its SDK or its tooling. It can depend on
the core crates, the SDK and the tooling, by path or at a pinned revision. Nothing outside
`experiments/` depends on it. No workspace of the repository holds it, so `ship`, the CI and the root
`just` recipes do not build or test it.

## `private-bunker`: the private bunker and the private Earn spike

### What it is

A private bunker owner holds an Ed25519 key that signs only text. The owner's notes sit in the
Helius Privacy Rings pool, under one shared PDA of the ring program, so no transaction names the
owner.

- `circuits/` holds three Groth16 circuits and their shared gadgets, built with Xark 0.4.0.
  `bunker-register` registers an owner once. `bunker-spend-small` and `bunker-spend-large` prove
  that a registered owner signed a text of up to 552 or 1,224 bytes. Each circuit is its own Cargo
  workspace. `verifier/` holds the committed verifier of the seeded test setup.
- `programs/` is a Cargo workspace for the onchain crates. `private-earn` is the ring program. Its
  `execute` runs any registry implementation for a shielded owner, as one buffer PDA with a float.
  Its private instructions (`register`, `shield_private`, `transfer_private`, `execute_private`)
  build only with the `test-private` feature. `bunker-proof` checks the text commitment and the
  proofs onchain.
- `private-text/` renders the text that the owner signs for a private spend, and the message that
  derives the owner's keys. The ring program and the spike build the same text from it.
- `spike/` is the client and the surfnet tests of the private Earn spike, and the `bunker-setup`
  binary that creates the ring and its user tree on a surfnet.
- `private-earn-spike.md` is the spike's plan and findings. `DESIGN.md`, 4.17, describes the design.

### State

These pass at the commit that moved the experiment here:

- The offchain workspace: format, Clippy with every feature, and 7 unit tests (`private-text` 2,
  `spike` 5).
- The programs workspace: both builds of `private-earn`, format, Clippy with every feature, 19
  tests of the default build, 32 tests of the `test-private` build, and the test verifier gate.
- The circuit tests: `bunker-register` 3, `bunker-spend-small` 12, `bunker-spend-large` 2, and
  one ignored test in each.

These are stale or broken:

- The surfnet tests (`spike/tests/bunker.rs`, `spike/tests/surfnet.rs`) are `#[ignore]`. They did
  not run in this move. They need a mainnet-fork surfnet with Privacy Rings, Photon and the prover.
- The service routes of the private bunker (`/v1/bunker/private/*`), the playground's browser
  prover, `crates/prover-wasm` and `e2e/bunker-private.mjs` are deleted. The Bunker mode of the
  playground is now the Vector wallet, and nothing called them. Git history keeps them, before the
  commit that cut the couplings to this experiment. A browser demo needs a new host for the routes.
- The owner is a bare Ed25519 key with its own derivation message. It is not a Vector wallet. The
  public bunker program that it was built beside is deleted.
- The relay of a ring transaction is gone from `intents-check-call` and `intents-client`. A
  relayer that pays for the ring program's instructions needs a new relay check.
- `circuits/bunker-testing/Cargo.lock` is out of date, so `cargo test --locked` fails in that
  folder. The crate builds as a dependency of each circuit.
- The circuits' keys come from a seeded setup. Anyone can forge a proof under them, so they are for
  tests only. `bunker-proof` refuses the test verifiers unless `INTENTS_TEST_VERIFIERS=1`.
- The ring program is not deployed on any cluster.

### Dependencies

- The core crates and the SDK at the git revision `e600d326`: `spec`, `engine`, `render`,
  `inner-intent`, `owner-schemes`, `client`, `compiler`, `planner`, `registry-client`,
  `privacy-rings`, and the tooling crate `chain`. The ring program calls the registry's
  `begin_inner_intent` and `end_intent`, which exist at that revision and not in this tree. A move to
  the current crates needs a port to the registry's `execute`.
- `programs/build-sbf.sh` builds the ring program. The spike's surfnet tests load the registry's
  build from `programs/target/deploy`, which must come from a checkout of `e600d326`.
- The `spr-*` 0.10.0 crates of Privacy Rings, and the Zolana artifacts that
  `programs/tools/fetch-zolana.mjs` fetches for a surfnet.
- The `xark` CLI 0.4.0 for the circuits' builds, keys and verifiers.

### Build and test

`just` recipes in `private-bunker/justfile` run from that folder:

```sh
cd experiments/private-bunker
just check                # both workspaces: format, Clippy, tests, and the verifier gate
just circuits             # the circuit tests, and a rebuild of each committed verifier
just keys                 # the seeded proving keys under each circuit's target/xark
just spike-bunker         # the owner's private spends on a running surfnet
just spike-private-earn   # the private Earn spike on a running surfnet with Privacy Rings
```
