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

## What runs on devnet

Send, stake with a validator, stake with Jito, and unstake run through the service. Swap, earn,
launch, mint, Marinade, multisigs and the label book show their sentences and sign nothing yet.
