# @sdp/intents-verifier

Verifies an SDP intents transaction for its signer, before it signs. It renders the plan message
that the transaction proves, and refuses it unless that is the message that the plan shows and
every instruction is in a `begin_intent` segment.

The package runs the Rust verifier of `crates/verifier-wasm` as WebAssembly. Registry signing
review reads the registry and the other verification accounts from two independently operated RPC
providers configured by the signer. Each provider must report the same cluster. The verifier
refuses signing if either provider fails or if the providers return different account owners,
lamports, or data. It also checks that the providers agree on whether each account exists.

`src/index.ts` preserves the public imports. Types, verification, WebAssembly memory, binary encoding,
RPC, and response parsing use separate files. The verifier parses RPC and WebAssembly responses before it returns typed values.
Malformed responses fail with `VerifyError`. RPC batching and verification rounds remain the same.

```ts
import { Verifier } from "@sdp/intents-verifier";
import verifierWasm from "@sdp/intents-verifier/verifier.wasm?url";

const verifier = await Verifier.load(verifierWasm);
const proven = await verifier.verifyMessage(
  messageBytes,
  plan.message,
  { primary: primarySigningRpc, secondary: independentSigningRpc }
);
```

`verifyMessage` throws `unproven` or `messageDiffers` unless the transaction proves `plan.message`
and every instruction is in a segment. `verifyMessage` and `reviewTransaction` report invalid
provider configuration as `rpcSources`, disagreement as `rpcMismatch`, and failures as `rpc`.
Use a single loopback endpoint for a local development validator. Use independently operated
providers on different HTTPS hosts for a public cluster. A mainnet RPC requires both providers
even through a loopback proxy. For a local mainnet fork, use Surfpool's `--genesis-hash` to assign a
development hash. In Rust, configure the second provider
with `Client::with_signing_rpc`, or use `--signing-rpc` on `sdp-intents verify` and `send`.

`inspectMessage` reads one RPC for display. `Verifier.step` returns a display report from the
accounts supplied by the caller. `verifyMessage` returns the signing proof.

In Node, pass the bytes of `verifier.wasm` to `Verifier.load`, because `fetch` does not read files.
`Verifier.step` runs one step with no IO, for a caller that reads accounts its own way.

The verifier takes a message of any version: legacy, v0, or v1. A provider's signed transaction has
no `begin_intent`, so the verifier proves none of its instructions.

`Verifier.ownerSignature(owner, text, signed, rpc, bunker?)` checks the owner's signature of a bunker
text. It takes no owner kind. It reads the kind from the account of `bunker`, or before `open` from
the owner's key account, and an ML-DSA-44 key from that account. The result names the kind.

A bunker is the address of the create key that signs its `open`, and a vault is the address of the
bunker and an index. No address derives from the owner, so the owner can change.
`Verifier.bunker({ createKey })` derives the bunker and vault 0, and `Verifier.bunker({ bunker,
vaultIndex })` derives another vault. `Verifier.ownedBunkers(owner, ownerKind, rpc)` reads the
owner's key account and each bunker that it lists, and answers the bunkers that still name the
owner.

## Build

The module is not committed. Build it from the Rust crate, with the toolchain that
`rust-toolchain.toml` pins:

```sh
pnpm --filter @sdp/intents-verifier build:wasm
```

## Checks

```sh
pnpm --filter @sdp/intents-verifier typecheck
pnpm --filter @sdp/intents-verifier lint
pnpm --filter @sdp/intents-verifier test
```

`e2e/run.mjs` verifies every e2e plan with this package, next to the CLI and the service.
