# Intents playground

An explorer for the intents registry: an interface is an endpoint, an implementation is a
provider behind it, and an intent is the request. It reads the registry on a local surfnet through
`intents-service`. `packages/sdp-intents/DESIGN.md`, section 4.14, describes it. A devnet build
runs at `registry.chewing.glass`, as "Hosted on devnet" below says.

The backend's [source guide](../../crates/service/README.md) describes its controllers, request contracts, and service operations.

## Run it

Each step runs in its own terminal, from the repository root.

1. Start a surfnet that forks mainnet:

   ```sh
   surfpool start --network mainnet --genesis-hash 11111111111111111111111111111112 --no-tui --no-studio --no-deploy --airdrop-amount 0
   ```

2. Place the programs, fund the playground wallets, and publish the definitions. `just playground`
   in the repository root runs this step and the next one:

   ```sh
   just build-programs idl fetch-zolana
   cargo build -p intents-cli -p intents-service -p intents-test-provider -p intents-local-wallet
   node programs/tools/deploy-surfnet.mjs
   node e2e/playground.mjs
   ```

3. Start the Privacy Rings indexer and prover, the Jupiter wrapper, the stand-in provider, the
   local wallet, and the service. The wallet holds the playground's keys: it builds Privacy Rings
   spends when the page asks, checks each spend's statement before it signs, and sends. The service
   holds no signing key. Explicit relay execution calls the configured Kora signer. It runs a prover for a build that asks it to prove:

   ```sh
   node programs/tools/zolana-services.mjs &
   node adapters/jupiter.mjs &
   ./target/debug/intents-test-provider &
   ./target/debug/intents-local-wallet --wallets target/playground/wallets --ring-indexer http://127.0.0.1:8784 --ring-asset EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v &
   ./target/debug/intents-service --allow-tamper --prover http://127.0.0.1:3001
   ```

4. Build the verifier module, start the playground, then open <http://localhost:5178>:

   ```sh
   pnpm --filter @intents/verifier build:wasm
   pnpm --filter intents-playground dev
   ```

To browse the devnet registry instead, point the page at the devnet service and devnet's RPC:

```sh
VITE_PLAYGROUND_SERVICE=http://127.0.0.1:8790 VITE_PLAYGROUND_RPC=https://api.devnet.solana.com \
  pnpm --filter intents-playground dev --port 5181
```

The page still lists the local wallet's keys, which hold nothing on devnet.

### Hosted on devnet

`scripts/host.mjs` builds the page for devnet and deploys it to Cloudflare Pages. See
`devnet/README.md`, "Hosted wallet". The browser calls public devnet itself, because
`VITE_PLAYGROUND_PAGE_RPC` names it. Public devnet refuses calls from Cloudflare's servers, so no
function forwards `/rpc`. `functions/api` forwards to the service through the wallet's proxy. The
hosted page has no local wallet and no Jupiter wrapper, so `/wallet` and `/adapter` answer 501.
`public/_headers` makes the page cross-origin isolated, as the dev server does.

To enable registry transaction signing against a remote cluster, set `VITE_PLAYGROUND_REVIEW_RPC`
to an independent browser-accessible RPC for the same cluster. The page reads both directly.
Browser RPC URLs must be safe to publish in the bundle. The local surfnet uses `/rpc`.

`just idl` writes the IDL of each Anchor program, and `deploy-surfnet.mjs` places each IDL beside
its program, so Solana Explorer decodes the registry's instructions and errors.

The wallets are new keys in `target/playground/wallets`, funded by cheatcodes. They hold
nothing on a real cluster.

## What it shows

- The registry: an accordion of each organization's interfaces and the implementations behind
  each interface. Each `.` in an interface name opens a group, so `chewing.glass/multisig.propose`
  is `chewing.glass` › `multisig` › `propose`. A search filters interfaces and implementations by id
  and opens the groups that hold a match. A switch shows unapproved implementations.
- The interface page: the display template as the title, the inputs as a form, the postconditions
  as guarantees, and each implementation with whether its `applies` checks hold.
- Solana Privacy Rings, on an interface with a shielded implementation: each wallet's private
  balances in the default ring, and a button that shields 1 SOL. `private.shield`, the
  `privacyRings.token.transfer` implementation of `token.transfer`, and `private.unshield` move SOL and
  SPL tokens into, inside, and out of the ring. Each implementation states its spend: the notes it
  creates, and what it deposits and withdraws. `privacyRings.token.transfer.shieldFirst` is a flow: it
  shields public funds, then transfers them. The tree lists the circuit that each spend proves
  with.
- Try it: each HTTP call of the request as a numbered card, with its code in curl, TypeScript, and
  Rust, and its answer. A transfer is two calls: `POST /v1/intents` to the service, then `POST
  /send` to the local wallet. An amount is a decimal, which the service converts with the mint's
  decimals. The answer's `progress` starts folded, because the caller only sends it back. A step to
  sign shows its message as it is, with the known name beside each address that the text holds in
  full, and `@intents/verifier` checks it in
  the browser as soon as it arrives. The verifier reads the registry from the surfnet's RPC
  through the dev server's `/rpc`, never from the service. `Sign and send` stays off until the
  verifier proves the step's message. A landed step shows each balance that it changed. A flow
  adds a wallet `build` for each private spend and a `continue` call after each step, and shows
  its steps as a bar. "Run every call" makes every call without a click. A run lives in memory: a
  change to the request starts a new run, and the Interface and Implementation tabs keep it.
- Browser wallet: the header's wallet menu lists each Wallet Standard wallet that registers, and a
  test key. The wallet signs transactions from its own account, and the surfnet funds that account
  when the wallet connects. To use a browser wallet, install its extension, open the playground, and
  pick it in the wallet menu. The test key is an Ed25519 key in the page. It signs messages with no
  prompt and signs no transaction.
- Vector wallets: `#vectors` opens the panel of `@intents/client/vector-wallets`. A Vector wallet
  holds its owner's key, and the owner signs the text that the registry renders for an intent.
- Bunker mode: a switch in the wallet menu. The connected wallet owns a Vector wallet, which the
  page finds or creates. A request that names the wallet's system wallet runs as three calls:
  `POST /v1/vector-wallets/prepare`, the wallet's `signMessage` with `POST /v1/vector-wallets/submit`,
  and the transaction that the owner pays for. The browser reviews the text with `@intents/verifier`
  before the wallet signs it. In this mode the sidebar lists the wallet's label book and each
  organization list, an address field offers "Add label", and the menu sets the wallet's message
  lifetime and allows chewing.glass intents. Each change is one signed text.
- Private bunker: `e2e/bunker-private.mjs` drives the service's private routes
  (`/v1/bunker/private/*`) as a page would. The prover of `prover.worker.ts` proves a spend in a
  worker with xark-wasm (`just build-prover`). The dev server serves the page cross-origin
  isolated, so the worker proves on every core.
- Deprecation: a deprecated interface or implementation shows a badge in the tree and on its
  candidate, with its replacement and end of life, and the first answer lists the warnings.
- Interface: the selected interface, its authorities and versions, and its document as the registry holds it.
- Implementation: the selected implementation, its versions, and its document as the registry holds it.

"Try to break it" holds the attacks. "Tamper with the transaction" makes the service change one byte
of a built instruction. The verifier still proves the plan's message, because it reads only
`begin_intent`, and `begin_intent` refuses the transaction when the wallet sends it.

The Ondo implementations route through the Jupiter wrapper, at tier 2. Their side panel has a switch that
makes the wrapper also approve an attacker, which the segment's assertions refuse. The test
provider's implementation returns a transaction that the provider signed, at tier 3. Turn both onchain
checks off to accept it. The browser's verifier proves none of its instructions, because no
`begin_intent` holds them. Hastra's implementations show the request interfaces, which settle later.

A builder cannot name its rent payer as one of its own accounts yet, so a wallet that deposits into
a vault cannot also pay the fee. The playground defaults the fee payer to `alice` for that reason.

### Local Kora relay

With the surfnet running, start the backend with `just playground-kora`.
This builds a pinned Kora CLI and applies the account-creation compatibility patch.
The source and binary stay under `target/kora`. No Docker or Redis is required.
The frontend starts with its usual dev command.

Kora holds a separate funded test key. The local wallet does not hold that key.
The runner stores keys in the ignored `target/playground/kora` directory and authenticates Kora calls.
Set `INTENTS_BUNKER_RELAY_MINT=<mint>` and `INTENTS_BUNKER_RELAY_FEE=<base-unit amount>` before
starting the backend to price the relay in an SPL Token or plain Token-2022 mint.
The Vector routes use this relay when a request asks for it.
