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

## Post-quantum owner

The connect page offers a post-quantum bunker (`src/onboarding`). The create flow makes a 24-word
mnemonic and shows it once. The page derives an ML-DSA-44 key from it with `@sdp/owner-keys` and
stores only the key's seed, encrypted with a passkey's PRF secret. It never stores the mnemonic.
The restore flow takes the words again. The relay then registers the key account
(`POST /v1/owner-keys`) and opens the bunker, and the owner approves the open text with one passkey
prompt. A retry continues from the step that failed. Each signature unlocks the seed for one call
and zeroes the secret key after it signs.

A send that does not fit one transaction with its 2,420-byte signature goes in two: the relay first
writes the signature to its signature buffer, then sends the execute that reads it.

On devnet the passkey signs in the wallet's origin. A mainnet build must name another signer
origin: `SIGNER_ORIGIN` has the type `SignerOriginOf<typeof CLUSTER>`, so a mainnet build with the
wallet's own origin does not type-check, and the page refuses a relying party that is the wallet's
host or a parent domain of it.

## Smoke suite

`pnpm -C apps/wallet smoke` drives the wallet in headless Chromium against devnet. It opens a copy
of a Chromium profile whose IndexedDB for `http://localhost:5180` holds the test key, so the
original profile never changes. It checks seven things:

1. The page loads its vault, holdings and book with no console errors.
2. A send previews its signed text, and the intent names its parties by labels only.
3. A send of 0.001 SOL to a book label signs and lands. Only this case spends.
4. A multisig page shows its book label, and a `propose transaction send …` preview builds.
5. A vote button of a proposal writes its command in the bar, and the preview builds. The case
   skips when it finds no button. Set `WALLET_SMOKE_PROPOSAL` to require a specific proposal.
6. A list slot keeps the caret after a value, and Tab completes.
7. A quote suggests a deposit's minimum shares as the first row, a click writes it into the command,
   and the preview builds. The case skips when the vault holds none of the deposit's asset.
8. A withdrawal of all shares finds its asset, a quote suggests its minimum, a click writes it into
   the command, and the preview builds. The case skips when the vault holds no shares.

| Variable                  | Use                                                                                                                      |
| :------------------------ | :----------------------------------------------------------------------------------------------------------------------- |
| `WALLET_SMOKE_PROFILE`    | The Chromium profile with the test key. Required. It may be in `/tmp`, because the suite reads only a copy.              |
| `WALLET_URL`              | The wallet. Default `http://localhost:5180`. Another origin is served through `localhost:5180`, where the key is.        |
| `WALLET_SMOKE_LIBS`       | `LD_LIBRARY_PATH` for the browser, when the host lacks its libraries.                                                    |
| `WALLET_SMOKE_FONTCONFIG` | `FONTCONFIG_FILE` for the browser.                                                                                       |
| `WALLET_SMOKE_CHROMIUM`   | Another browser binary. Default: the headless shell of `@playwright/test`.                                               |
| `WALLET_SMOKE_RECIPIENT`  | The book label that the send cases name. Default `solflare-main`.                                                        |
| `WALLET_SMOKE_PROPOSAL`   | A followed multisig address and a usable proposal index, separated by `#`. The vote case fails if its button is missing. |
| `WALLET_SMOKE_MULTISIG`   | The book label of the multisig that the proposal case uses. Its vault must hold 0.001 SOL. Default: the first one.       |
| `WALLET_SMOKE_DEPOSIT`    | The deposit command of the quote case. Default `deposit 1 usdc into kamino lend usdc`.                                   |
| `WALLET_SMOKE_WITHDRAW`   | The withdrawal command of the lookup case. Default `withdraw all shares from kamino lend usdc`.                          |
| `WALLET_SMOKE_SPEND`      | `0` leaves out the case that spends.                                                                                     |
| `WALLET_SMOKE_RPC`        | An RPC for the page's public devnet calls, so the public rate limit does not fail a case.                                |

`intents/scripts/ship.mjs` runs the suite as its last phase. It reads these variables from
`intents/devnet/.env.local` and sets `WALLET_SMOKE_RPC` to its private RPC proxy. A failed case
saves a screenshot under `test-results/smoke`.

## Hosting

The service runs on Cloud Run (`intents/crates/service/cloud-run.yaml`). The wallet runs on
Cloudflare Pages at `bunker.chewing.glass`, and `intents/scripts/host.mjs` deploys both. See
`intents/devnet/README.md`, "Hosted wallet". In Pages, `functions/api/[[path]].ts` forwards `/api/*`
to the service, so the page calls only its own origin. The `Bunker wallet deploy` workflow builds
the verifier module and the wallet and deploys both from protected `main` after the
`wallet-production` environment approves the job. Configure the environment to require reviewers and
allow deployments from `main`. Set the `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` secrets on
that environment. Set the Pages variable `SERVICE_ORIGIN` to the HTTPS origin of the service. The
function forwards only API requests and serves JSON responses with a restrictive content policy.

## What runs on devnet

The wallet knows no action, protocol or input by name. It offers one command for each interface that
the chosen organizations' registry approves, and takes the grammar from the interface's display and
input declarations. A signer is the acting address, a `new` signer gets a fresh key, a default fills
what the command leaves out, and a read may fill structural inputs. A lookup read fills an input that
the vault fixes, such as a withdrawal's asset, once the command names the vault. It also finds the
share mint, so `withdraw all shares from kamino lend usdc` counts the held shares. State economic bounds in the
command, such as `swap 1 sol for devusdc pool orca min out 10`. When the mint is an output,
enter the bound in base units. The bound's quote read suggests a value as the first row of the
list. A click, Tab or Enter writes it into the command, so the signed text holds the value that the
person accepted. A failed quote shows as the bound's problem. The service's matches pick the implementation, or the command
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

Each proposal row shows a button for each offered action that its multisig and index fill, whose
verb starts with approve, reject or execute. Approve and reject show while the proposal is active
and the vault has not approved it, and execute once the approvals reach the threshold. Each needs
the vault's permission. A button shows only when the action fits, as an optional choice fits above.
A button writes the command into the multisig's bar.
