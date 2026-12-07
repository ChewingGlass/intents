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
`VITE_SERVICE_URL` and `VITE_RPC_URL`. The sidebar's Registry item opens `VITE_REGISTRY_URL`, which
defaults to a registry explorer on port 5181. See `apps/intents-playground/README.md`.

Public devnet closed its RPC faucet. On first connect, the page shows its fee payer's address. Fund
it at faucet.solana.com, and the page moves the spare SOL into the vault.

## Hosting

The service runs on Cloud Run (`intents/crates/service/cloud-run.yaml`). The wallet runs on
Cloudflare Pages, and `functions/api/[[path]].ts` forwards `/api/*` to the service, so the page calls
only its own origin. The `Bunker wallet deploy` workflow builds the verifier module and the wallet
and deploys both from protected `main` after the `wallet-production` environment approves the job.
Configure the environment to require reviewers and allow deployments from `main`. Set the
`CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` secrets on that environment. Set the Pages
variable `SERVICE_ORIGIN` to the HTTPS origin of the service. The function forwards only API
requests and serves JSON responses with a restrictive content policy.

## What runs on devnet

The wallet knows no action, protocol or input by name. It offers one command for each interface that
the chosen organizations' registry approves, and takes the grammar from the interface's display and
input declarations. A signer is the acting address, a `new` signer gets a fresh key, a default fills
what the command leaves out, and a read may fill structural inputs. State economic bounds in the
command, such as `swap 1 sol for devusdc pool orca min out 10`. When the mint is an output,
enter the bound in base units. The service's matches pick the implementation, or the command
names one after `via`. The implementation
binds the read implementation of each read. The service renders the text and the guarantees.

When no implementation applies, the wallet tries the listed choices of each optional input that the
command leaves out (`src/fill/fit.ts`). A choice fits when an implementation applies with it and each
read answers. The wallet writes one fitting choice into the command, and marks several in the list.

Suggestions come from the input's type and label kind: the held tokens and the organization's lists,
the label book, and one table of live entries for validators, stake accounts, multisigs and
proposals (`src/model/live.ts`).

Multisigs are Squads v4 multisigs on devnet, with the vault as a member. `create multisig` in the box
creates one, and the multisig's page adds it by address. On that page, `propose transaction` takes
any other command, which vault 0 signs. The owner's book holds the multisigs that the owner added:
adding one is a `labels.add` of the kind `multisig`, and its label is its name.
