# Imperial (Solana perps) — raw research notes, 2026-12-04

Working files: `/home/noah-prince/.claude/jobs/ffb363d3/tmp/perps/imperial/`
(docs/llms-full.txt, api/openapi.json, api/markets.json, bin/*.so + *.strings, tx/*, scripts/*).
Third-party clone: `src/imperial-metric-terminal/repo` (Asymmetra/metric-terminal @ 0a4ff49e, 2026-08-18).

## 0. Identity and candidates

| Candidate | Evidence | Verdict |
|---|---|---|
| **Imperial, imperial.trade (formerly imperial.space)** | docs.imperial.space 301 -> https://docs.imperial.trade/ ; docs list two mainnet programs; security.txt in both binaries says `name: Imperial Armada` / `Imperial Passthrough`, `project_url: https://imperial.space` | **The match.** |
| GitHub org `imperial-space` (https://api.github.com/orgs/imperial-space) | blog imperialspace.net, location Russian Federation, no Solana repos | Unrelated name collision. |
| "Imperial Hackathon / Imperial AI Agent Hackathon" repos | agent-economy hackathon on Solana devnet | Unrelated (events, not a venue). |
| Community repos naming Imperial perps: Logtun/imperial-toolkit, raunit-dev/impulse, Asymmetra/metric-terminal, Solizardking/* | All say "not affiliated", all are HTTP API clients | Third-party clients only. No official SDK repo found. |

Secondary sources (not relied on for facts): quicknode builders-guide "imperial-by-imperial", defillama.com/protocol/imperial, rootdata, cryptorank (seed $1.5M led by Foundation Capital, 2026-10-06 — UNVERIFIED).

History (from metric-terminal `metric-frontend/src/lib/imperial/types.ts` and OpenAPI `underwriter` field):
Imperial began as a **passthrough router** over other venues ("underwriters"):
`0 Jupiter Perps, 1 Flash Trade, 2 Phoenix, 3 GMTrade, 4 Flash V2, 5 Pairs, 6 Touch (binary options), 7 Armada`.
Today the OpenAPI says: "Send `7` (Armada). `2` (Phoenix, retired) is accepted only for closing or adjusting legacy positions. `0`,`1`,`3`,`4`,`5`,`6` belong to retired venues and are refused."
So the current product is **Armada**, Imperial's own engine. It is not a front end on Drift/Phoenix/Jupiter any more.

## 1. Programs (mainnet), status, docs

Source: https://docs.imperial.trade/imperial/security-of-funds.md

| Program | Address | RPC check (getAccountInfo, 2026-12-04) |
|---|---|---|
| Imperial (perps engine, "Armada", crate `imperial_sunrise`) | `ARmavNtb6xs7SpH3geahw434fwTrVw5BSvJf36CAbWKB` | executable=true, BPFLoaderUpgradeable, programData `2DD5z2YttYSFRzaTrmgTvAE6pixdHVUYkjfa5wR1Zps3`, upgrade authority `AvnjAe6rFSwwFyhZCVgmsmqkPHLupJqAQnzN3QHad2gs`, last deploy slot 477005605, ELF 515,000 B |
| Imperial Passthrough (profiles and orders, crate `imperial_passthrough`) | `pASsDHVUtgG5uomQ29SVMv1sQxon4Gi6g5bJV7KKqZ8` | executable=true, programData `98S8zNyNEAoysWeT1dDMT3t6BSs2oXBHH632VP2Kvskb`, same upgrade authority, last deploy slot 474639143, ELF 1,092,320 B |
| Squads vault (upgrade authority + admin) | `AvnjAe6rFSwwFyhZCVgmsmqkPHLupJqAQnzN3QHad2gs` | system account, ~2.71 SOL |
| Operator / order bot (signs almost every tx) | `68ZCuYyR1vQwmvDb77YFBumHTfCVNjt6p8C4UpniHwS3` | observed in tx sample |
| Ed25519-verified price signer in settle txs | `9gKEEcFzSd1PDYBKWAKZi4Sq4ZCUaVX5oTr8kEjdwsfR` | message starts with Pyth Lazer Solana magic `75d3c793`; that this key is Pyth's Lazer signer is UNVERIFIED |

- Devnet: both program ids return `null` on api.devnet.solana.com. No devnet deployment found.
- Docs claim "Upgrades are deployed from verifiable builds". https://verify.osec.io/status/<id> returns `is_verified:false` for both. Source is not public. CLAIM UNVERIFIED.
- No Anchor IDL account: computed IDL addresses `36bZLGPGe6X6yuAoBm2GrXRndijjFPXuYxcSGaxDVvqL` (Armada) and `CX3xREh7droxWBQtDWQjktbTyz6gEV2CMtbR5gebWZtf` (Passthrough) do not exist. Both programs are **Pinocchio** (strings `crates/pinocchio_program_utils/src/derive.rs`), not Anchor. No published IDL, no Codama, no official Rust/TS SDK.
- Docs: https://docs.imperial.trade/ (llms index https://docs.imperial.trade/llms.txt, full https://docs.imperial.trade/llms-full.txt).
- API: base `https://api.imperial.trade/api/v1`, reference https://api.imperial.trade/api/v1/docs, OpenAPI https://api.imperial.trade/api/v1/openapi.json.
- security.txt contact: email hunter@bj.xyz, policy https://imperial.space/security.

## 2. Model

From docs (llms-full.txt sections Liquidity, Order Types, Prices, Margin, Liquidation, Funding) and binary strings.

- **Liquidity / pricing:** "Every order is priced off Lighter and Hyperliquid together ... fills you at the best combined price ... Imperial's own market makers quote against your order." The operator hedges each order off-chain (Lighter, Hyperliquid) and records the fill on Solana. Program string: "A fill with no external trade id is not auditable but fill reported venue", "Fill venue is not the venue this position is hedged on". It is a **hedged principal / RFQ-like model with an off-chain fill**, not an onchain orderbook or AMM.
- **Async, request/fulfil.** Not synchronous.
  1. Order created in Passthrough (order PDA + USDC escrow), or a market order goes straight to an Armada **request** (`sunreq` PDA).
  2. Operator hedges off-chain.
  3. Operator calls Armada settle with fill notional/base/venue trade id plus an Ed25519-verified Pyth Lazer price. Program refuses a fill worse than `expected_price` by more than `slippage_bps`.
  4. Request is reaped (account closed).
  Docs: "A market order must execute within about a minute of being recorded, or it expires and is refunded." Request carries `expiry_slot`. Limit orders: "Imperial holds the order and makes it live once the mark price comes within 2–4.5% of your limit" — off-chain trigger, executed by keeper.
- **Who signs orders:** the operator, not the user. Docs: JWT from `POST /mobile/connect` + `/mobile/exchange` "is a Solana-signature-anchored delegation: anyone holding it can place orders from the associated wallet's profiles." metric-terminal `trade-flow.ts`: "Imperial executes orders via its delegated order bot (server-side, off the client's transaction) — only deposit/withdraw are client-signed txs." Tx sample confirms: every Passthrough create_order and every Armada request/settle in 80 sampled txs had exactly one signer, `68ZCuY…`. The user wallet appears as a non-signer account (some user wallets hold 0 lamports).
  Program strings do allow user signing on some paths: Passthrough "Wallet or operator must be signer", "Order cancelled by wallet", "Signer delegate set/cleared"; Armada "Signer is neither the account's user nor the operator". Whether a wallet can self-sign create_order end to end is UNVERIFIED.
- **CPI:** both programs log "Privileged instruction refused: invoked via CPI" (operator instructions check stack height). Whether user-signable instructions accept CPI is UNVERIFIED.
- **Accounts:** wallet -> Passthrough `user` -> 6 `profile` PDAs (index 0..5). Each profile is a system-owned PDA that owns a USDC ATA (cash). Armada holds position collateral in its `vault` USDC ATA and per-profile margin accounts ("seats": 0 = cross, 1/2 = isolated).
- **Collateral:** USDC only (`EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v`). SOL sent to the deposit address is converted off-chain.
- **Markets:** 343 entries at `GET /armada/markets` (crypto, US equities, commodities, FX, rates, pre-IPO). Asset is a 16-byte ASCII key onchain (e.g. `BTC\0…`).
- **Liquidation:** keeper only. "Liquidation isn't permissionless." Isolated: the position's remaining collateral is kept as the fee. Cross: full liquidation of all cross positions, fee = each position's maintenance rate on mark notional, capped at equity. Imperial absorbs bad debt, with no ADL. Program instructions: liquidation.rs, staged_liquidation.rs (events SunriseLiquidationBegin/Record/Finalize/Abort, SunriseLiquidate).
- **Funding:** continuous per-second accrual on **entry notional**. Settled on increase/reduce/close/liquidation. The rate "follows prevailing funding for the same market". Onchain `sunfund` accumulator per asset. Config bounds `max_funding_rate_1e12 in 1..=694444`, `max_funding_staleness_secs`.
- **Profit hold:** a profit that cannot be checked against Pyth ("verification price") is held up to 8 h. Platform-wide profit withdrawal is rate-limited (`profit_cap_1h`, `treasury_cap_24h`). The loss "lien" system (`sunlien`, events `snrLien1`) holds this.
- **Pause:** guardians pause, only the multisig unpauses. Closes and withdrawals still work.
- **Fees:** 1 bp open + 1 bp close. `fee_1e6 must be at most 1000 (10 bp)` is an onchain bound. The docs' "can never exceed 0.10%" matches 10 bp. Builder fee up to 10 bp.

## 3. Instructions (from mainnet tx sample; names inferred from logs/strings, layouts inferred from bytes)

Discriminator = first byte of ix data (Pinocchio). All integers little-endian.

### Passthrough `pASs…`

| disc | name (inferred) | signer seen | accounts (order) | data |
|---|---|---|---|---|
| `0x03` | create_order (log "Order created") | operator | 0 global_settings `5cRBwzfnwuBGm4EviXmC6WJGtTRbs2jJHUCLH5bpXZ6r`, 1 order PDA (w), 2 order escrow USDC ATA (w, created idempotently), 3 user acct, 4 profile PDA, 5 profile USDC ATA (w), 6 wallet (not signer), 7 USDC mint, 8 system, 9 token, 10 operator/payer (S) | 73 B: `[0]=03`, `[1..17]` venue tag `"imperial-sunrise"`, `[17..33]` asset[16] (`"QQQ"`), `[33..41]` u8 flags (observed `00 01 00 01 fd 00 00 00`: side, action, order_type, …, bump?), `[41..49]` size_usd u64 (1e6), `[49..57]` collateral u64 (1e6), `[57..59]` slippage_bps u16, `[59]` underwriter u8 (=7), `[65..73]` trigger_price u64 (1e9). Field order past offset 33 is INFERRED from one sample. |
| `0x05` | consume order into Armada (log `SunriseConsume counter= side= action= size_usd= collateral= trigger_price= slippage_bps=`, "Sunrise order consumed") | operator | global, order PDA, order escrow, user acct, profile, profile ATA, operator S, wallet, token; CPIs Armada `0x03` | 81 B, mostly zero, includes trigger price |
| `0x08` | cancel order (log "Order cancelled by operator") | operator | global, operator S, … , token | 9 B: disc + u64 |
| `0x0d` | withdraw profile -> wallet (log "Withdrawn N from profile 0") | **wallet** | 0 profile PDA, 1 user acct, 2 wallet (S), 3 profile USDC ATA, 4 wallet USDC ATA, 5 USDC mint, 6 token | 17 B: disc, u64 profile_index, u64 amount |
| `0x42` | market open via Armada (CPIs Armada `0x03`) | operator | 0 global, 1 user, 2 profile, 3 wallet, 4 operator S, 5 profile USDC ATA, 6 USDC ATA (?), 7 Armada config, 8 Armada vault, 9 vault USDC ATA, 10 Armada request PDA, 11 (closed) position/margin PDA, 12 token, 13 system, 14 Armada program, 15–17 Armada market accounts (margin `sunmargin`, funding `sunfund`) | 113 B; tail embeds the Armada request bytes |
| `0x43` | move cash profile -> Armada margin (CPIs Armada `0x12`, log `SunriseDeposit profile= amount= margin_collateral= gross_notional_usd= seat=`) | operator | … | 41 B: disc, u64, u64 amount, asset[16], … |
| `0x4a` | (open with escrow release; log "Sunrise escrow released N") | operator | 20 accounts incl. Armada | 113 B |
| (other) | strings: set/clear signer delegate, set_wallet_fee_tier, update order (trigger/ratchet/indicator), execute_dca_leg, reclaim SOL, rip meter (points), guardian set/pause, credit_season_points | — | — | — |

Deposit (API `POST /deposit/build-tx`) is "create user-account PDA if needed + profile USDC ATA, then transfer USDC from the wallet's USDC ATA into the profile's USDC ATA". This is a plain SPL transfer to an ATA of a PDA. NOT DECODED from a tx; sample had none.

### Armada `ARma…`

| disc | name (inferred) | signer | accounts | data |
|---|---|---|---|---|
| `0x03` | request (event `snrRqst1`) | operator | 0 operator S, 1 config `EP1U2mnN5ubYd8P5st2SGPNaBfE8XbBrC5oHYGpCamp8`, 2 vault `HY6K2hWFtD95QJWLTcAk4nXCvKz4qhDty9v6UpBPkYQ8`, 3 vault USDC ATA `Cvg1AyL2JdWLuuuzJ37oAXQyKXFXX65nRYWeKC2XwjG1`, 4 profile PDA, 5 profile USDC ATA, 6 wallet, 7 request PDA, 8 position/margin PDA, 9 token, 10 system, 11–13 market accounts (margin, funding, …) | 81 B: `[0]=03`, `[1..17]` asset[16], `[17..25]` size_usd u64 (1e6), `[25..33]` expected_price u64 (1e9), `[33..41]` expiry_slot u64, `[41..49]` request id u64, `[49..51]` slippage_bps u16, `[51]` side u8 (0 long, 1 short), `[52]` action u8 (0 increase, 1 decrease), `[53..57]` flags (seat/margin mode? `01 00 ff 01`), `[57..65]` collateral u64, `[77]` u8 (bump?). Offsets [17..52] are checked against the `SunriseConsume` log values. |
| `0x04` | settle/accept fill (event `snrAcpt2`) | operator | 0 operator S, 1 config, 2 vault, 3 request PDA, 4 position, 5 margin, 6 …, 8 operator, 9 system, 10–12 market accts, 13 Instructions sysvar | 65 B; preceded in the tx by an Ed25519 verify ix carrying a Pyth Lazer message |
| `0x06` | reap request (log `SunriseReap id= asset= settled_at_slot= slot=`) | operator | vault, vault ATA, request, rent dest, operator S, token | 1 B |
| `0x0b` | withdraw margin -> profile (event `snrWdrw1`) | operator | operator S, config, vault, vault ATA, margin, profile ATA, token, market acct | 9 B: disc + u64 amount |
| `0x0c` | publish funding rate (asset key + i64 rate) | operator | operator S, config, `sunfund` PDA, system | 33 B: disc, asset[16], i64 rate, u8 … |
| `0x12` | deposit to margin (log `SunriseDeposit …`) | operator (via Passthrough CPI) | … | 33 B |
| `0x2b` | lien update (event `snrLien1`) | operator | … incl. Instructions sysvar | 17 B |
| others (strings) | config init/set, guard set, feeds set, held release, guardian pause/set, lien policy, liquidation begin/record/finalize/abort/liquidate, market risk/tiers, move between seats, portfolio limits/correlations/loading, treasury set/withdraw/return/recover, vault init/fund/withdraw, tour grant/end/complete, reject, expire | operator/authority | — | — |

## 4. Onchain-checkable state

Armada account tag = byte 0, version/variant = byte 1.
- type `0x01`, 144 B: config (`["config"]`). Holds the Squads authority at [8..40], operator `68ZC…` at [40..72] and parameters.
- type `0x03`, 88 B: vault (`["vault"]`), vault USDC ATA at [8..40].
- type `0x05`, 200 B: margin account (`["sunmargin", profile, asset16]`). Observed: profile at [8..40], wallet at [40..72], asset[16] at [96..112], balances after. Field offsets past 112 UNVERIFIED.
- type `0x05` variant `0xfe`, 184 B, and type `0x04`, 144 B: lien / position records (`0x04` holds profile, wallet, asset `HYPE`, u64s that look like collateral, notional, base and entry price 1e9). Which one is `sunpos` is UNVERIFIED.
- type `0x06`, 232 B: per-asset funding accumulator + margin-tier table (`["sunfund", u8 1, asset16]`). Asset at [8..24], then rate/timestamps, then (notional cap u64, bps/rate u64) rows.
- type `0x0c` 704 B, `0x0d` 10,208 B, `0x11` 176 B: guard/feeds/portfolio tables (UNVERIFIED which).
- Request (`["sunreq", wallet, id u64]`) is closed after settle and reap, so it exists only while pending.

Passthrough:
- user (`["user", wallet]`), 128 or 176 B: wallet [0..32], u64 [32..40], **next order counter u64 [40..48]**, created_at i64 [48..56], bump/flags [56], u64 [64..72] (points?), … Other offsets UNVERIFIED.
- profile (`["profile", wallet, idx u8]`): system-owned, no data. Its USDC ATA is the cash balance.
- order (`["order", profile, counter u64]`): an order PDA plus its own USDC ATA escrow. Struct layout NOT DECODED. No resting order was sampled.
- global_settings (`["global_settings"]`), 200 B: authority, operator `68ZC…` at [32..64], guardians.

Seeds confirmed by deriving PDAs and matching mainnet accounts: user, profile, order, global_settings, config, vault, sunmargin, sunfund, sunreq. Seeds for position (`sunpos`), isolated seat (`iso`) and the other accounts are UNVERIFIED.

Program-enforced checks (from error strings):
- slippage/worst price: "Fill {} worse than expected {} by more than {}", "slippage_bps = 0 would leave the user's band unbounded", "Slippage exceeds 100%".
- expiry: "Request expired at slot", "expiry_slot out of range".
- reduce-only semantics for action=1: "A decrease releases the position's collateral and adds none", "No open position to decrease", "Close of {} base exceeds the {}", "Request runs the opposite side of the open position".
- leverage: "Gross notional {} would exceed {} collateral at {}x", "Size {} is above the market's margin table", `max_leverage must be in 1..=100` (config). Docs show 238x for BTC, which conflicts with this config bound. Possibly a different scale: UNVERIFIED.
- Pyth band: "Price {} is off the Pyth band at …", "Mark {} is further than {}: unverified".
There is no client order id field in either the API or the request layout. There is no explicit reduce_only flag. `action=1` (decrease) acts as reduce-only.

Events, emitted with `sol_log_data` and an 8-byte ASCII tag:
- `snrRqst1` (64 B): id u64, size_usd u64, expected_price u64, expiry_slot u64, collateral u64, asset[16], slippage u16, side u8, action u8, …
- `snrAcpt2` (192 B): id, expected price, notional, base(1e9), …, fill price, …, asset[16] ×2.
- `snrWdrw1` (88 B), `snrLien1` (104 B), `snrLqBs1`, `snrLqLg1`.
Text logs: `SunriseConsume`, `SunriseDeposit`, `SunriseReap`, `SunriseReject id= asset= category= venue_error= refunded=`, `SunriseExpire`, `SunriseLiquidate profile= mmr= fee= gross_at_mark= settled=`, and more.

## 5. Leverage, margin, liquidation price

- Onchain: initial-margin check at request (gross notional vs collateral × max leverage), tier tables per market (`market_tiers.rs`), maintenance and portfolio margin (`portfolio.rs`), liquidation is keeper-run and program-checked.
- Liquidation price is computed **off-chain by the API**. There is no SDK.
  - `GET /api/v1/armada/liquidation-preview?wallet&profileIndex&asset&side&sizeUsd&collateralUsd&limitPrice&marketPrice&sentCollateralUsd&seat` projects it.
  - Position rows carry `ourLiquidationPriceUsd` (`GET /positions`, ws `position_state`).
  - `GET /armada/margin` returns balance and withdrawable.
- Formulas (docs): equity = collateral + uPnL at mark − funding owed. Liquidate when equity < maintenance. Maintenance = Σ notional × tier bps, minus the portfolio-margin credit on cross. Initial: entry notional ≤ collateral × max leverage, and the fee counts: shown max = L ÷ (1 + L × fee).
- Community calculator (not official): https://github.com/Logtun/imperial-toolkit.

## 6. Read-side (wallet display without getProgramAccounts)

- A. From wallet W: user = PDA(pASs, ["user", W]). profiles i = 0..5: PDA(pASs, ["profile", W, [i]]). Cash = ATA(profile_i, USDC). Armada margin per (profile, asset) = PDA(ARma, ["sunmargin", profile_i, asset16]). This needs the asset list (343 markets), so it is 6 × 343 candidate addresses for an exhaustive batch. Open orders: PDA(pASs, ["order", profile_i, n]) for n < user.counter (u64 @40). Counters are global per user, not per profile (UNVERIFIED), and closed orders leave gaps, so the scan is unbounded. In practice use `GET /api/v1/orders?walletAddress=` and `GET /api/v1/positions?walletAddress=` (no security scheme declared in the OpenAPI) or a gPA memcmp on profile.
- B/C. Position and order struct offsets are only partly decoded (see §4). UNVERIFIED.
- D. Mark = Pyth Lazer "index" price (ws `mark_price_update` venue `index`, source `pyth_lazer`). Onchain it arrives as an Ed25519-signed Lazer payload inside settle/liquidation txs. It is not a stored oracle account. The funding accumulator is the `sunfund` PDA per asset. The funding rate is pushed by the operator via `0x0c`.
- E. All account-level numbers come from the API (`/armada/margin`, `/positions`, `/armada/liquidation-preview`). No view instruction was found.
- F. No onchain market registry was found. Per-asset `sunfund` accounts carry the asset key and tier table. Market metadata (sizeDecimals, priceDecimals, minBaseAmount, minQuoteAmount, tiers) comes only from `GET /api/v1/armada/markets`.

## 7. Fit with the intents system (assessment)

- Deposit: fits a static recipe. Create the user PDA and the profile USDC ATA idempotently, then SPL-transfer wallet ATA -> ATA(profile_i). Postcondition: USDC outflow = amount, to a PDA-derived ATA. The user-account init instruction is not decoded.
- Withdraw profile -> wallet (`0x0d`): fits. It is user-signed, has a fixed account list and data `[0x0d, u64 profile_index, u64 amount]`. Inflow to the wallet ATA is checkable. Withdrawal from Armada margin back to the profile is operator-only (`0x0b`).
- Place / cancel / modify / close orders: **does not fit the "user signs a tx, postconditions checked in the same tx" model.** Orders are placed by Imperial's operator under a JWT delegation. Fills are asynchronous: an off-chain hedge, then an operator settle seconds later. The user's transaction, if one exists, can only show escrow movement and a request or order PDA. Position, fill price and margin change in a later operator transaction. Privileged instructions refuse CPI, so a builder program cannot drive them.
