# Intents service

The service exposes the local intents prototype over HTTP. It reads registry documents from the chain.

```text
src/
  lib.rs          Module declarations and public exports
  main.rs         Startup and command-line configuration
  state.rs        Shared service state
  controllers/    Route declarations and typed HTTP handlers, grouped by resource
  requests/       Serde request contracts
  http/           JSON extraction, response serialization, limits, metrics, and RPC budgets
  services/       Registry, wallet, planning, and intent operations
    intents/      Progress, execution, outcomes, versions, and flow bindings
    planning/     Plan construction, inputs, execution, references, and verification
```

Controllers extract typed requests and call service operations. Route declarations select a fixed RPC budget and metric name.
One middleware enforces the budget and records the result. The JSON response serializer reads the request's RPC counters.
This organization adds no RPC calls. Existing route budgets and concurrency limits remain the same.

Request types describe HTTP fields. Registry-defined inputs remain JSON because each interface defines their shape.
The compiler still validates these inputs and reports unknown plan fields with JSON pointers.
Malformed HTTP field types return `400 invalidRequest`. Compiler diagnostics return `422 invalidIntent`.
Progress version 3 stores exact document pairs by request, step, and recovery occurrence.
An older continuation requires the original application version to interpret its history.
A continuation compares each confirmed transaction with the planned message or caller-compiled instruction set.
An expired attempt with unknown history remains pending until the RPC reports its outcome.
The read endpoint applies `allowUnapproved` during registry resolution. It omits this HTTP field from compiled intent options.

Wallet resolution reads the chain before an operation uses a bunker signing authority.
Progress cannot deserialize an internal signer. Continuations resolve the wallet again.
The authorization checks do not depend on the controller or a client-provided signer.

## Provider endpoints

The service uses public HTTPS endpoints by default. Local tests can set `SDP_INTENTS_PROVIDER_ORIGINS`
to a comma-separated list of exact loopback origins such as `http://127.0.0.1:8791` and start the
service with `--endpoints local`. The CLI uses the same environment variable for local providers.
The chain RPC URL has no effect on provider access.

## Bunker relay

`--bunker-kora <url>` enables relay execution through a Kora server at a loopback HTTP URL.
Kora holds the fee payer's key. The service holds no key. `INTENTS_KORA_API_KEY` authenticates its
calls to Kora. `--bunker-relay-fee` is the fee for each signature, in base units of
`--bunker-relay-mint`. The vault pays it once for each key that signs the transaction.

The relay starts only on loopback by default. `--bunker-kora-unsafe-public` permits a public
listener. Kora still listens on loopback.

Sponsored setup requires one `--bunker-sponsor-owner <address>` for each eligible owner, or
`--bunker-sponsor-any-owner` for every owner. The service starts with `--bunker-sponsor-any-owner` only
when `--cluster` is `devnet` and the RPC returns the devnet genesis hash.
`--bunker-sponsor-budget <lamports>` sets the total budget. The default budget is zero.
The service reserves the current rent and network fee before asking Kora to sign.
Each grant permits one attempt. A failed send keeps its reservation because it may settle later.
Restarting the process reloads the configured grants and budget.

A sponsored ML-DSA-44 owner also gets one key registration (`POST /v1/owner-keys`) from the same
budget. Its key account costs about 0.153 SOL of rent, which does not come back. The service reads
the key account first. It continues a partial account with the same key, answers a complete one
with a `null` signature, and refuses an account with another key with a 409.

`POST /v1/bunker/relay` takes an optional `signatureBuffer`, the message that writes an execute's
signature to Kora's signature buffer for the bunker. The gateway admits only Kora's canonical write
for the executed bunker, and Kora lands it before the execute.

Run checks from the repository root:

```sh
cargo test -p sdp-intents-service -p sdp-intents-chain
cargo clippy -p sdp-intents-service --all-targets --all-features -- -D warnings
```
