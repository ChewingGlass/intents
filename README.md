# Intents

Intents describe a Solana transaction as an interface and an implementation that a registry onchain
holds. A wallet shows the signer a message that the transaction proves, and the transaction checks
itself onchain against the registry.

| Path | What it holds |
| :-- | :-- |
| `intents/` | The Rust workspace: the spec, the planner, the service, the CLI, and the programs |
| `intents/definitions/` | The interfaces and implementations that the registry publishes |
| `apps/intents-playground/` | A local explorer for the registry |
| `packages/sdp-intents-verifier/` | The transaction verifier for TypeScript, built from the Rust verifier |
| `packages/sdp-intents/DESIGN.md` | The design |

`intents/README.md` shows how to build and test. `intents/devnet/README.md` shows the devnet
deployment.

This is a prototype. Its programs are not audited.
