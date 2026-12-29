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

## Builder programs and verified builds

An implementation version and a Vector preview state the facts of each builder program. The
service reads them from the program data on the chain: the last deploy slot, the upgrade
authority, and the executable hash. The hash is the SHA-256 of the program data after its 45-byte
header, without its trailing zero bytes. `solana-verify get-program-hash` computes the same hash
([`get_binary_hash`](https://github.com/solana-foundation/solana-verifiable-build/blob/master/src/main.rs)).

The verified-build status comes from the OtterSec API, `GET <base>/status/<program>`
([source](https://github.com/otter-sec/solana-verified-programs-api)). It is a hint for the owner.
No plan, refusal or scope decision reads it.

- A build is verified when a build of a repository gives the deployed executable. A builder
  writes the repository, the commit and the build arguments into a PDA of the otter-verify program
  `verifycLy8mB96wd9wqq3WDXQwM4oU6r42Th37Db9fC`. Its seeds are `"otter_verify"`, the signer and
  the program ([source](https://github.com/otter-sec/otter-verify)). Any key can write a PDA. The
  API uses the PDA of the program's upgrade authority or of a key that OtterSec trusts. Then it
  builds the repository and compares the hashes.
- Each cluster has its own server. `https://verify.osec.io` serves mainnet, and
  `https://verify-devnet.osec.io` serves devnet since 2026-11-20
  ([CLI change](https://github.com/solana-foundation/solana-verifiable-build/blob/master/src/api/client.rs)).
  The [Solana docs](https://solana.com/docs/programs/verified-builds) still say that remote
  verification works only on mainnet. That statement is out of date. Localnet has no server.
- `--verified-builds-api <https://host>` sets the server, and `off` turns the check off. The
  default is the server of `--cluster`, and none on localnet.

The service trusts the API for no decision, and states the status as one of three values:

- `verified`: the API says that the build is verified, and its `on_chain_hash` and
  `executable_hash` both equal the hash that the service computed from the chain.
- `unverified`: the API answered, and the build is not verified or a hash is different.
- `notChecked`: the cluster has no server, or the API did not answer in 2 seconds, answered with
  an error, or answered in an unknown form.

What happens when the API changes:

- It fails or is slow: the status is `notChecked`, and the wallet shows no badge. The service asks
  again after 30 seconds, so a request does not wait for each timeout.
- It lies: it can call an unverified build verified only when it states the deployed hash, so the
  lie is about the repository. The wallet then shows a "Source verified" badge that links a
  repository that does not build the program. It can also call a verified build unverified, and
  the badge is then missing. The owner can check a repository with `solana-verify`.
- It is stale: the service keys its cache by the deploy slot and the executable hash, and the API
  caches its answer for about 5 minutes. A redeploy therefore gets a new answer. A verification
  that is new to the API can show as `unverified` for up to 10 minutes.
- It disappears: every status is `notChecked`, as if the cluster had no server.

The fetch goes only to the configured host over HTTPS. It follows no redirect, reads at most
8 KiB, and builds the URL from the base58 program address. A client links a repository only
when it is an `https://` URL.

Run checks from the repository root:

```sh
cargo test -p intents-service -p intents-chain
cargo clippy -p intents-service --all-targets --all-features -- -D warnings
```
