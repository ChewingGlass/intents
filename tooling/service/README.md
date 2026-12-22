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
  services/       Registry, Vector wallet, planning, and intent operations
    intents/      Progress, execution, transaction outcomes, and versions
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

## Provider endpoints

The service uses public HTTPS endpoints by default. Local tests can set `INTENTS_PROVIDER_ORIGINS`
to a comma-separated list of exact loopback origins such as `http://127.0.0.1:8791` and start the
service with `--endpoints local`. The CLI uses the same environment variable for local providers.
The chain RPC URL has no effect on provider access.

## Vector relay

`--kora <url>` enables relay execution of Vector wallets through a Kora server at a loopback HTTP URL.
Kora holds the fee payer's key. The service holds no key. `INTENTS_KORA_API_KEY` authenticates its
calls to Kora. `--relay-fee` is the price for each signature of the transaction, in base units of
`--relay-mint`. A transaction that a new key also signs pays twice the price. The Vector wallet pays
the fee inside the signed transaction.

The relay starts only on loopback by default. `--kora-unsafe-public` permits a public listener.
Kora still listens on loopback.

Run checks from the repository root:

```sh
cargo test -p intents-service -p intents-chain
cargo clippy -p intents-service --all-targets --all-features -- -D warnings
```
