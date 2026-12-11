default:
    @just --list

fmt:
    cargo fmt --all

check:
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo build -q -p sdp-intents-engine --target thumbv7em-none-eabi
    cargo build -q -p sdp-intents-verifier-wasm --target wasm32-unknown-unknown
    RUSTDOCFLAGS="-D warnings" cargo doc -q --no-deps --workspace
    cargo run -q -p sdp-intents-cli -- lint

lint-definitions *paths:
    cargo run -q -p sdp-intents-cli -- lint {{paths}}

build:
    cargo build --workspace

test:
    cargo test --workspace

unit-test:
    cargo test --workspace --lib

# The onchain programs are a separate workspace, with its own Cargo.lock.
build-programs:
    programs/build-sbf.sh

# The IDL of each Anchor program, in `programs/target/idl`. `deploy-surfnet.mjs` places each one
# beside its program, so that Solana Explorer decodes the instructions.
idl:
    cd programs && cargo run -q -p sdp-intents-idl

# The bunker circuits' prover as WebAssembly, in `apps/intents-playground/public/prover`. Needs the
# `wasm-bindgen` CLI at the version that `crates/prover-wasm` pins.
build-prover:
    node apps/intents-playground/build-prover.mjs

# The verifier as WebAssembly, in `packages/sdp-intents-verifier/wasm`. The playground and the e2e
# verify with it.
build-verifier:
    node packages/sdp-intents-verifier/build-wasm.mjs

# The mainnet programs that the tests run, checked against their pinned hashes.
fetch-programs:
    node programs/tools/fetch-programs.mjs

# Helius privacy rings: Zolana's programs, localnet accounts, Photon, and prover, checked against
# their pinned hashes. `deploy-surfnet.mjs` places them when they are here.
fetch-zolana:
    node programs/tools/fetch-zolana.mjs

# Zolana's Photon indexer and prover against a running surfnet. It runs in the foreground.
zolana rpc="http://127.0.0.1:8899":
    node programs/tools/zolana-services.mjs {{rpc}}

test-programs: build-programs fetch-programs idl
    cd programs && cargo test --workspace

# A local surfnet that forks mainnet, for `e2e`. It runs in the foreground.
surfnet:
    surfpool start --network mainnet --genesis-hash 11111111111111111111111111111112 --no-tui --no-studio --no-deploy --airdrop-amount 0

# The whole flow against a running surfnet: place the programs, publish the definitions, then plan,
# verify, and send intents with every onchain check on, then send one privately through the ring.
e2e rpc="http://127.0.0.1:8899": build-programs build-verifier fetch-zolana
    cargo build -q -p sdp-intents-cli -p sdp-intents-service -p sdp-intents-test-provider -p sdp-intents-local-wallet
    node programs/tools/deploy-surfnet.mjs {{rpc}}
    node e2e/run.mjs {{rpc}}

# A bunker as a Squads v4 member against a running surfnet: it proposes, approves, and executes a
# transfer from the multisig's vault through the service.
e2e-squads rpc="http://127.0.0.1:8899": build-programs
    cargo build -q -p sdp-intents-cli -p sdp-intents-service -p sdp-intents-local-wallet
    node programs/tools/deploy-surfnet.mjs {{rpc}}
    node e2e/squads.mjs {{rpc}}

# The ring program for local tests, in `programs/target/local-test`.
build-private-earn:
    INTENTS_TEST_VERIFIERS=1 programs/build-sbf.sh --manifest-path private-earn/Cargo.toml --features test-private --sbf-out-dir target/local-test -- --locked

# The bunker circuits' builds and proving keys, under each circuit's `target/xark`. The setup is
# seeded, so the keys match the committed verifiers (`circuits/*/verifier`). Anyone can forge a
# proof under them, so they are for tests only. Needs the `xark` CLI (`cargo install xark-cli
# --version =0.4.0`).
bunker-keys:
    for circuit in bunker-register bunker-spend-small bunker-spend-large; do (cd circuits/$circuit && xark build && xark setup --deterministic-rng 4242); done

# A bunker owner's private spends (`crates/private-earn-spike/tests/bunker.rs`) against the surfnet
# that `spike-private-earn` needs.
spike-bunker: build-programs build-private-earn
    cargo test -p sdp-intents-private-earn-spike --features private-earn --test bunker -- --ignored --nocapture

# The private Earn spike (`packages/sdp-intents/specs/private-earn-spike.md`) against a running
# surfnet with Privacy Rings, Photon, and the prover (`just surfnet`, `deploy-surfnet.mjs`, `just zolana`).
spike-private-earn: build-programs
    cargo test -p sdp-intents-private-earn-spike --features private-earn --test surfnet -- --ignored --nocapture --test-threads 1

# A surfnet for `apps/intents-playground`: place the programs, fund the playground wallets, publish
# the definitions, then serve the API with those wallets. It runs in the foreground.
playground rpc="http://127.0.0.1:8899" kora="": build-programs build-private-earn idl build-verifier build-prover fetch-zolana
    cargo build -q -p sdp-intents-cli -p sdp-intents-test-provider -p sdp-intents-local-wallet
    cargo build -q -p sdp-intents-service --features private-bunker
    cargo build -q -p sdp-intents-private-earn-spike --features private-earn --bin bunker-setup
    node programs/tools/deploy-surfnet.mjs {{rpc}}
    node e2e/playground.mjs {{rpc}}
    bash -c 'trap "kill 0" EXIT; node programs/tools/zolana-services.mjs {{rpc}} & node adapters/jupiter.mjs & ./target/debug/sdp-intents-test-provider {{rpc}} & sleep 3 && ./target/debug/sdp-intents-local-wallet --rpc {{rpc}} --wallets target/playground/wallets --ring-indexer http://127.0.0.1:8784 --ring-asset EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v & node programs/tools/playground-service.mjs {{rpc}} {{kora}}'

build-kora:
    node programs/tools/build-kora.mjs

playground-kora rpc="http://127.0.0.1:8899": build-kora
    just playground {{rpc}} target/kora-bin/kora

e2e-bunker-kora rpc="http://127.0.0.1:8899" service="http://127.0.0.1:8787":
    node e2e/bunker-kora.mjs {{rpc}} {{service}}

# An ML-DSA-44 owner on devnet through `devnet/start.mjs`: register the key, open, fund and send.
e2e-devnet-ml-dsa-44 funder service="http://127.0.0.1:8790":
    node e2e/devnet-ml-dsa-44.mjs --funder {{funder}} --service {{service}}

# Owner-configured message lifetimes and pending-message invalidation through local Kora.
e2e-bunker-expiry rpc="http://127.0.0.1:8899" service="http://127.0.0.1:8787":
    node e2e/bunker-expiry.mjs {{rpc}} {{service}}

# An owner's rotation to another Ed25519 key and to an ML-DSA-44 key, after `just playground-kora`.
e2e-bunker-rotation rpc="http://127.0.0.1:8899":
    node e2e/bunker-rotation.mjs {{rpc}}

# A new vault and the scope's changes through admin intents, after `just playground-kora`.
e2e-bunker-admin rpc="http://127.0.0.1:8899":
    node e2e/bunker-admin.mjs {{rpc}}
