# Intents wallet

A wallet for Vector accounts on devnet. The owner's wallet signs only texts, and a text verifier
program checks each signature. Kora pays every network fee, and the account's vault (its system PDA)
pays the relay. Design: `packages/intents/research/vector-text-verifiers.md`.

## Run it

```sh
pnpm --filter @intents/verifier build:wasm
cargo run -p intents-service -- --cluster devnet --rpc https://api.devnet.solana.com --listen 127.0.0.1:8790
pnpm --filter intents-wallet dev
```

The dev server forwards `/api` to the service on port 8790. A build for the hosted demo reads
`VITE_SERVICE_URL` and `VITE_RPC_URL`. The sidebar's Registry item opens `VITE_REGISTRY_URL`, which
defaults to a registry explorer on port 5181. See `apps/intents-playground/README.md`.

Public devnet closed its RPC faucet. On first connect, a wallet that holds devnet SOL opens and
funds the vault in one approval. Otherwise the page shows the vault's address, and the person funds
it at faucet.solana.com.

The wallet plugin remembers the connected wallet. On a later visit the page shows the frame of the
wallet page while the wallet reconnects and the session starts (`src/ShellSkeleton.tsx`). It shows
the connect page only when setup fails, asks for funds, or finds no wallet to reconnect.

## Words and screens

The page says "label", never "contact", and "scope", never "list". A description does not repeat its
title, background goes behind an info icon, and a warning about funds or a change that cannot be
undone stays on screen. A sentence names no raw id or address. A visual change ships with
screenshots at desktop width and at 390 px, which `scripts/wallet-spec.mjs` takes. The full rules are
in `AGENTS.md`, "Words and UI text".

## Accounts, scopes and owners

- One key opens many accounts, each at an index. `src/devnet/session.ts` finds them with
  `POST /v1/vector-wallets/discover`: the derived indexes of the own scope and of each shared scope that the owner joined,
  plus the accounts that this browser recorded. The page derives each address itself and drops any
  the service names that it cannot reproduce. The Wallets page switches and opens accounts.
- A scope is a registry account that limits an account. A new account has an own scope with the
  registry's default entries, or joins a shared scope. The Scope page reads it, and the owner edits an
  own scope with registry scope intents. A new account opens with one signed text (`bunker.open`)
  that names it and its own scope in its own label book, `Bunker <index>` or the name that the
  owner typed, and `<name> scope`. Custom
  entries join the same text. The create sends the vault the rent for it (`fundLamports`), so the
  owner signs once. A shared scope that does not permit `bunker.open` gets no open text.
  `POST .../setup` creates a shared scope and an account under it.
- The Owner key page moves an account with Vector `Migrate` to a new Ed25519 key, after that key
  signs a test message.
- An ML-DSA-44 owner needs a payer wallet that signs v1 transactions, which the page does not wire
  yet (`src/devnet/ml-dsa-44-wallet.ts`).

## Smoke suite

`pnpm -C apps/wallet smoke` drives the wallet in headless Chromium against devnet. It opens a copy
of a Chromium profile whose IndexedDB for `http://localhost:5180` holds the test key, so the
original profile never changes. It checks these cases:

1. The page loads its vault, holdings and book with no console errors.
2. A send previews its signed text, and the intent names its parties by labels only.
3. A send of 0.001 SOL to a book label signs and lands.
4. A multisig page shows its book label, and a `propose transaction send …` preview builds.
5. A vote button of a proposal writes its command in the bar, and the preview builds. The case
   skips when it finds no button. Set `WALLET_SMOKE_PROPOSAL` to require a specific proposal.
6. A list slot keeps the caret after a value, and Tab completes.
7. A quote suggests a deposit's minimum shares as the first row, a click writes it into the command,
   and the preview builds. The case skips when the vault holds none of the deposit's asset.
8. A withdrawal of all shares finds its asset, a quote suggests its minimum, a click writes it into
   the command, and the preview builds. The case skips when the vault holds no shares.
9. A new bunker shows the name that its open text gave it on the Wallets page. The seed signs
   `open bunker as smoke-vault` through the command bar.
10. Two sends typed with `then` preview as one text. The first send becomes step 1, and the signed
    text holds both amounts.
11. `allow everything from chewing.glass` lands, then a deposit of 0.001 SOL into Kamino Lend SOL
    takes its vault and its quoted minimum shares with Tab, lands, and shows as a position.
12. A swap of 0.001 SOL for devUSDC takes its quoted minimum with Tab and lands. The quote reads
    Orca's devnet pools, so the case fails when those pools hold no liquidity.
13. `create multisig of smoke-vault needing 1` lands, and the wallet opens the page that names it.

Cases 11 to 13 are the only checks of the Kamino, Orca and Squads builders against the devnet
programs, which differ from the mainnet programs that the builders' tests run. Together they
spend about 0.0053 SOL of the vault and leave 0.001 SOL of Kamino shares, devUSDC and a multisig
behind. The seed funds each run's vault with 0.06 SOL, so the funder pays nothing more.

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
| `WALLET_SMOKE_SPEND`      | `0` leaves out the cases that spend.                                                                                     |
| `WALLET_SMOKE_RPC`        | An RPC for the page's public devnet calls, so the public rate limit does not fail a case.                                |

The registry explorer has its own suite, which only reads. See `apps/intents-playground/README.md`,
"Smoke suite". `scripts/ship.mjs` runs the suite as its last phase, before the registry's. It reads these variables from
`devnet/.env.local` and sets `WALLET_SMOKE_RPC` to its private RPC proxy. A failed case
saves a screenshot under `test-results/smoke`.

## Hosting

The service runs on Cloud Run (`tooling/service/cloud-run.yaml`). The wallet runs on
Cloudflare Pages at `bunker.chewing.glass`, and `scripts/host.mjs` deploys both. See
`devnet/README.md`, "Hosted wallet". In Pages, `functions/api/[[path]].ts` forwards `/api/*`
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
proposals (`src/model/live.ts`). A row notes why its value cannot work only when every route
refuses a value that the person gave. A route that refuses a placeholder, or an input that a lookup
fills, says nothing about the command. The X-ray of a planned command lists each route that the
service weighed: the one that the intent names, and why each other one does not apply.

Multisigs are Squads v4 multisigs on devnet, with the vault as a member. `create multisig` in the box
creates one, and the multisig's page adds it by address. On that page, `propose transaction` takes
any other command, which vault 0 signs. The owner's book holds the multisigs that the owner added:
adding one is a `labels.add` of the kind `multisig`, and its label is its name.

A followed multisig's label names its account, which neither holds funds nor signs. In every other
address slot, such as a send's recipient, the label names the multisig's vault, and the account's
own address is a problem. Only a slot that asks for a multisig, and the address lists of the label
actions, take the account. The labels page shows each entry's kind, and a followed multisig's
vault.

A proposal states the rent cap that the service measures for its transaction
(`POST /v1/proposals/rent`), because a cap of zero fails any transaction that creates an account.
A command can state its own cap before the transaction, as `propose transaction rent cap <lamports>
send 1 sol to bob`.

Each proposal row shows a button for each offered action that its multisig and index fill, whose
verb starts with approve, reject or execute. Approve and reject show while the proposal is active
and the vault has not approved it, and execute once the approvals reach the threshold. Each needs
the vault's permission. A button shows only when the action fits, as an optional choice fits above.
A button writes the command into the multisig's bar.
