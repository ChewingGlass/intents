# Open intents: notes and sources (2026-12-04)

The full report is the agent's handback. These notes hold the sources and the facts it rests on.

## Sources read

- `~/source/intents/packages/sdp-intents/DESIGN.md` (2,721 lines, all of it).
- Registry: `intents/programs/registry/src/verify/{mod,check,remote_recipe}.rs`,
  `instructions/check_intent_after.rs`.
- Bunker: `intents/programs/bunker/src/{lib,execution}.rs`, `instructions/*.rs`;
  `intents/crates/bunker-text/src/{nonce,policy}.rs`; `intents/crates/inner-intent/src/intent.rs`.
- Lighthouse crate: `intents/crates/lighthouse/src/{guards,evaluate,controlled}.rs`.
- Engine: `intents/crates/engine/src/conditions.rs`.
- Definitions: `token.swap`, `vault.deposit`, `vault.withdraw`, `stake.liquid`, `token.transfer`,
  `vault.requestWithdrawal`, `multisig.propose`, `splToken.balance`, `orca.whirlpools.swap`.
- Perps research drafts: `../perps/drafts/interfaces/perp/*.json` (`readBound`), `../perps/phoenix-notes.md`.
- Pull program, cloned at `src/solana-pull-program` (commit 448b965, 2026-11-30): README,
  `program/src/{pull,create,helpers}.rs`, `packages/pull-core/src/{terms,constants}.rs`,
  `packages/sdk/e2e/order.ts`, test names in `tests/tests/flows.rs`.

## Facts the design rests on (verified in code)

1. `check_intent` (the path for programs that sign as a PDA) refuses remote recipes:
   `verify/check.rs:237-242`. So no bunker or Squads vault runs unknown instructions today.
2. `verify_intent` accepts a remote recipe only with assertions on and an `invokesOnly` list:
   `verify/mod.rs` (`RemoteNeedsAssertions`), `verify/remote_recipe.rs:51`.
3. The bunker invokes every inner instruction with the vault's seeds; the meta's role decides
   whether the vault signs: `inner-intent/src/intent.rs:181`.
4. Guards measure lamports, token amounts, token owner, delegate and close authority, and the
   authority fields of mints, stake accounts, nonce accounts and program data
   (`lighthouse/src/guards.rs`, `controlled.rs`). Nothing else.
5. The guarded set is every account that the span names writable, and the fee payer
   (`guarded_addresses`). The span cannot write any other account.
6. Rule 3 (`NoAuthorityChange`) is added for each present signer input
   (`engine/src/conditions.rs:100-106`).
7. A flow cannot state an inflow (DESIGN.md:2215). Computed read outputs run only offchain
   (DESIGN.md:2353).
8. The renderer prints an absent optional input as `none` (`render/src/template.rs:92`).
   No input display renders a Unix time; `utc_time` is used only by bunker text.
9. `vault.deposit`, `vault.withdraw` and `stake.liquid` bound an inflow of a mint that an output
   names. `token.transfer` has no inflow.
10. Pull: `Pull` takes `amount` out as the SPL delegate (the engine PDA), then moves `pay` from the
    spender and measures what reached `in.to` inside the same instruction (`program/src/pull.rs`).
    `in.min` is per pull, not a rate. `Terms::validate` requires a spender, a destination, or an
    `in`. `Create` carries the profile's `stale`; `Invalidate` raises it.
11. Pull program address `PULLrgDYqK1yFKVTSbWieX3ARP7U2XUyrjxWXqKgVzA` holds no account on devnet
    or mainnet (getAccountInfo, 2026-12-04).

## Drafts

- `drafts/interfaces/order/{post,cancel,status}.json`
- `drafts/implementations/sdp/order/{post,status}.json`
- `drafts/program/order.rs` (state layout with offsets, `fill` checks, instruction list)
- `drafts/texts.txt` (signed texts, filler transaction shape)
- `drafts/phase2/open-intent-input.json` (interface-only nested intent, openability rule)
