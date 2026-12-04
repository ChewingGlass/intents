# Bunker wallet

A wallet for a bunker vault on devnet. The owner's wallet signs only texts. The page's own fee
payer, an Ed25519 key that the browser keeps in IndexedDB, pays every fee and holds only devnet
SOL. Each action asks the intents service for a plan, shows the text that the owner signs, and
sends the transactions after the owner signs it.

## Run it

```sh
pnpm --filter @sdp/intents-verifier build:wasm
cd intents && cargo run -p sdp-intents-service -- --cluster devnet --rpc https://api.devnet.solana.com --listen 127.0.0.1:8790
pnpm --filter bunker-wallet dev
```

The dev server forwards `/api` to the service on port 8790. A build for the hosted demo reads
`VITE_SERVICE_URL` and `VITE_RPC_URL`.

Public devnet closed its RPC faucet. On first connect, the page shows its fee payer's address. Fund
it at faucet.solana.com, and the page moves the spare SOL into the vault.

## Hosting

The service runs on Cloud Run (`intents/crates/service/cloud-run.yaml`). The wallet runs on
Cloudflare Pages, and `functions/api/[[path]].ts` forwards `/api/*` to the service, so the page calls
only its own origin. The `Bunker wallet deploy` workflow builds the verifier module and the wallet
and deploys both. It needs the Pages variable `SERVICE_ORIGIN` and the repository secrets
`CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID`.

## What runs on devnet

Every action runs through the service: send, swap on Orca or Pump.fun, stake with a validator,
Marinade or Jito, unstake, earn on Kamino Lend, launch a coin, mint a collectible, and label an
address. Before a Jito stake, the page runs the stake pool's update when the pool is behind the
epoch. The fee payer pays for the update.

Multisigs are Squads v4 multisigs on devnet, with the vault as a member. The vault creates one
through `chewing.glass/multisig.create`, and proposes, approves and executes through the service.
A proposal is named by the intent that its stored check holds. Browser storage keeps the multisigs
that the owner added, under the vault.
