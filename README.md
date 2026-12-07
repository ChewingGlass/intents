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

## RPC

The devnet scripts, the service and the CLI read `RPC_URL`. `RPC_KEY`, when it is set, attaches to
`RPC_URL` as its `api-key` query, unless the URL holds one. Exported variables win over `.env.local` at
the repository root. Without `RPC_URL`, devnet uses its public RPC, and mainnet stops.

- With Doppler, `doppler setup` reads `doppler.yaml`: the project `intents` and the devnet config
  `dev_personal`. A Doppler token applies only to its folder and the subfolders. A token scoped to
  `~/source/intents-worktrees` covers every worktree. Elsewhere, set `DOPPLER_SCOPE` to the token's folder.
- Without Doppler, export `RPC_URL` and `RPC_KEY`, or write them to `.env.local`, which git ignores.

```sh
cd intents && node devnet/start.mjs --doppler
```

This is a prototype. Its programs are not audited.
