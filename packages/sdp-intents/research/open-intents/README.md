# Open intents: an outcome with no implementation

Research of December 2026 on intents that name an interface but no implementation, which anyone
may fill from a queue. Nothing here is built. Sources and verified facts are in `notes.md`. Drafts
are in `drafts/`: the `order.*` interfaces and implementations, a program sketch with its state
layout (`drafts/program/order.rs`), the signed texts and a filler's transaction (`drafts/texts.txt`),
and the generic layer (`drafts/phase2/`).

## Summary

**It fits, with additions, but not as an intent that the registry checks around a filler's
transaction.** If the owner's vault signs the filler's instructions, the guards see lamports, token
amounts and some authority fields only. A vault signature can also move a Core asset, withdraw a
position to another address, vote in Squads, or create a standing permission that drains the vault
later. Today the recipe rebuild and `invokesOnly` hold these shut, and a filler's route has neither.

**What works is a split:**

1. **Post** is an ordinary rebuilt intent. The owner's text, such as "post order 7: sell up to 100
   devUSDC for at least 0.52 SOL, falling from 0.55 by t1, in parts of at least 10, expires t2",
   moves the amount into an order's escrow and stores the terms. It reuses rendering, nonce lanes,
   expiry, cancel, the rent cap, Kora and Squads.
2. **Fill** needs no implementation. Anyone calls `order.fill`. Inside that one instruction the
   filler pays the owner at least the pro-rata minimum, measured on the owner's account, and only
   then does the order release the escrow to the filler. The owner's authority is never lent. The
   filler routes however it likes.

The interface's postconditions become the order's terms: `outflow` caps the release, `inflow` is
checked on every fill. Only "value for value" interfaces can be open (an outflow, an inflow and
`noOtherOutflows` of one signer, with every value from an input). `token.swap` qualifies. Authority
interfaces do not.

## Custody options

| | Bunker-native (funds stay in the vault) | Delegate (pull program) | Escrow in the order PDA (recommended v1) |
| :-- | :-- | :-- | :-- |
| A fill can fail because the owner spent the funds | Yes | Yes | No |
| Wallets | Bunker only | Keypair | Keypair, bunker, Squads |
| Native SOL | Yes | No | Yes |
| Trust added | A bigger bunker | The engine's upgrade authority reaches every enabled account | The order program's upgrade authority holds the escrows |

## Relation to blueshift-gg/solana-pull-program

Its `Pull` with `in` is the same atomic fill. Worth taking: delivery inside the instruction,
`stale` / Invalidate revocation, numbered accounts a wallet lists without `getProgramAccounts`, and
the rule that terms must pay the owner something. It differs in custody (an SPL delegate, one per
token account, unlimited), in having no signed text, and it is not deployed on devnet or mainnet.

A mandate is a standing grant recorded in the pull program's account, so creating one from a vault
changes none of the vault's accounts. Guarantees must therefore be worded to claim only what they
check (see DESIGN.md on guarantee wording).

## Perps

An open perp intent needs venue-delegated trading authority plus `readBound` evaluated onchain (see
`../perps/`). The better fit is a triggered intent: the owner signs a specific implementation, such
as a reduce-only close when the mark crosses a price, and anyone submits it.

## What a build would take

- An order program: `post`, `fill`, `cancel`, `close`, `invalidate_all`, and the builder
  `build_post_v1` in the same program.
- Definitions: `order.post` (async settlement), `order.cancel`, `order.status`, `order.list`,
  `order.post.quote`.
- Spec: a time display for `u64` inputs, and optionally a template clause dropped when its input is
  absent.
- No change to `verify_intent`, `check_intent` or Lighthouse.
- Critical under the SDLC: new custody and fund movement.

## Open questions

1. Escrow or vault custody by default?
2. Immutable order program after an audit, or a multisig upgrade authority?
3. A fixed limit (the filler keeps all surplus) or a falling Dutch auction?
4. Is the generic nested-intent layer worth it, or are swap orders enough?
5. Bracketed fills for fillers with no inventory, or are flash loans enough?
