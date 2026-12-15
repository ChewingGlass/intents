# Perpetual futures: Phoenix and Imperial

Research of December 2026 on whether perps fit the intents model. Nothing here is built. The raw
notes with every source link and byte offset are `phoenix-notes.md` and `imperial-notes.md`. Draft
definitions are in `drafts/`.

## Summary

**Phoenix: feasible.** Phoenix perps (program "Eternal") is live on mainnet with gated onboarding.
Fills are synchronous inside the place-order instruction, and each operation takes a fixed account
list, so one transaction can be rebuilt and checked. The blockers are in our spec:

1. An order moves no tokens. Position, collateral and resting orders live in Phoenix accounts, and a
   hot trader's state sits in global trees. A guarantee needs a generic postcondition over a read
   interface's output (S5).
2. Displays cannot show signed amounts or decimals per array element (S1, S2).
3. Trading needs capability flags that only a Phoenix co-signature grants. A bunker or Squads vault
   cannot get them today.

**Imperial: deposit and withdraw only.** Imperial hedges each order off chain on Lighter and
Hyperliquid, and an operator key signs every order, fill and cancel. No user transaction can place
an order or prove a fill. Its reads have no onchain index and need its HTTP API, or an indexed read
(S7).

## Phoenix facts

| Program | Address |
| :-- | :-- |
| Perps (prod) | `EtrnLzgbS7nMMy5fbD42kXiUzGg8XQzJ972Xtk1cjWih` |
| Perps (beta, on mainnet) | `phDEVv4w6BcfkLrLNeXr8HhhgQxnxziVGXpGPcaadMf` |
| Ember (USDC to PhUSD 1:1) | `EMBERpYNE6ehWmXymZZS2skiFmCa9V5dp14e1iduM5qy` |
| Hawkeye (read-only views) | `RiSeVw3ZjNfsaXPRb4mgaqYaEEt41pNNJoDvVh7pgQj` |

Neither perps program is on devnet. Sources: the Rise SDK (`Ellipsis-Labs/rise-public`, tag
`rise-rust-v0.17.0`), docs.phoenix.trade, perp-api.phoenix.trade. The program source and IDL are not
public.

- Trader PDA `["trader", authority, [portfolio, subaccount]]`. Subaccount 0 is cross.
- Order instructions: `PlaceLimitOrder`, `PlaceMarketOrder` (IOC with a worst price, FOK minimums),
  `CancelOrdersById`, `CancelAll`. Close is a reduce-only IOC. There is no modify and no settle.
- Prices are pushed into PerpAssetMap by Phoenix's oracle signers. Mark is a median of oracle spot,
  book and external perp prices.
- The venue enforces the IOC worst price, FOK minimums, reduce-only, initial margin, expiry and
  self-trade abort.
- Withdrawals draw on a global budget and can queue.

## Spec additions it needs (all generic)

| Id | Addition |
| :-- | :-- |
| S1 | Per-element `amount` display on array outputs |
| S2 | `amount` display on signed integers (PnL, funding, short size) |
| S3 | A recipe output bound to account bytes, such as a market's decimals |
| S4 | `invokesOnly` with a list of allowed instructions per program |
| S5 | `readBound`: run a read interface before and after the span and bound the change (`increase`, `decrease`, `unchanged`, `towardZero`, `atMost`, `atLeast`). The key addition. |
| S6 | `readRatio`: bound the ratio of two output deltas, such as a worst fill price |
| S7 | An `indexed` read recipe: an endpoint lists addresses, and every value is read onchain |
| S8 | Lighthouse account-data field checks for venues with fixed layouts |

## Proposed interfaces

Writes: `perp.deposit`, `perp.withdraw`, `perp.requestWithdrawal` (async), `perp.buy` / `perp.sell`
(IOC), `perp.bid` / `perp.ask` (limit), `perp.close`, `perp.cancel`. The side is the verb. Modify is
cancel plus place in one plan.

Reads for the wallet's positions view:

- `perp.position`: one market's size and quote basis. Checkable by S5.
- `perp.positions`: every position, with size, entry, mark, unrealized PnL, margin, leverage,
  liquidation price and funding.
- `perp.orders`: open orders, with per-side totals.
- `perp.account`: collateral, equity, free collateral, withdrawable, margins, leverage.
- `perp.markets`: symbols, decimals, mark, funding rate, open interest, maximum leverage.

On Phoenix each read costs 1 to 3 RPC calls, through its fixed global accounts and Hawkeye.
Liquidation price stays advisory: under a bunker, the program call depth to reach Hawkeye exceeds
the limit.

## Proof plan (Phoenix, mainnet fork)

1. Dump Eternal, Ember, Hawkeye and the fixed accounts at one slot.
2. Run a surfnet. Set the capability flags with a cheatcode.
3. Static recipes in Phoenix units first (deposit, market order on arena 0), which need no spec change.
4. Refusals: the IOC limit, reduce-only growth, a GTI change between prepare and send.
5. A `phoenix-builder` for buy, close, deposit and the position read.
6. Reads through `/v1/read`, compared with perp-api.phoenix.trade.
7. The bunker as the trader authority. Measure compute units (an order alone is about 378k).
8. Prototype S5 (`check_reads`) and show that an extra order fails it.

## Open questions

- Does Eternal reject an incomplete arena list, or a stale mark on a fork?
- How can a PDA trader be activated: a provider co-signer allowed for one instruction, or a grant off chain?
- Phoenix's funding sign and exact unrealized PnL formula. Hawkeye is authoritative.
- Imperial: can a wallet sign `create_order` itself? Its JWT delegation lets the token holder trade
  the wallet's profiles outside any intent.
