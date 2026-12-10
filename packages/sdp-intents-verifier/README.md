# @sdp/intents-verifier

Verifies an SDP intents transaction for its signer, before it signs. It renders the plan message
that the transaction proves, and refuses it unless that is the message that the plan shows and
every instruction is in a `begin_intent` segment.

The package runs the Rust verifier of `crates/verifier-wasm` as WebAssembly, so TypeScript
and `sdp_intents_client::Client::verify_message` refuse the same transactions. It reads the registry and
the accounts from the RPC that the caller names. The service that planned the transaction takes no
part. The verifier trusts the RPC, as the signer's wallet does.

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
  "https://api.mainnet-beta.solana.com"
);
```

`verifyMessage` throws a `VerifyError` unless the transaction proves `plan.message` and every
instruction is in a segment. The code is `unproven` or `messageDiffers`. `inspectMessage` returns
the same report without the refusal, for display only. A caller of `Verifier.step` gates on
`provenTransaction` of the verified result.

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
