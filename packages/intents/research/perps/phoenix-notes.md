# Phoenix perpetuals (Ellipsis Labs) — raw research notes, 2026-12-04

Sources (primary):
- Rise SDK (Rust + TS + Pinocchio CPI examples), MIT: https://github.com/Ellipsis-Labs/rise-public (clone at tag rise-rust-v0.17.0, master 2026-12-04)
  - program ids: rust/ix/src/constants.rs
  - instruction builders: rust/ix/src/{limit_order,market_order,cancel_orders,deposit_funds,withdraw_funds,register_trader,onboard_trader_delegated,order_packet,types,return_data,hawkeye}.rs
  - CPI contexts + account orders: rust/ix/src/cpi.rs
  - error + discriminator catalog (generated from IDLs): rust/ix/src/diagnostics/catalog.rs
  - account layouts: rust/accounts/src/{trader/mod.rs, orderbook/*, perp_asset_map/*, global_trader_index.rs, active_trader_buffer.rs, multi_arena.rs, pda.rs}
  - events: rust/events/src/market_events/orderbook.rs; rust/docs/event-indexing.md
  - margin math: rust/math/src/portfolio.rs, margin_calc.rs; ts/src/margin/liquidation.ts
  - hot/cold state: rust/docs/spline-onboarding.md, rust/core/src/trader_snapshot.rs
  - instruction byte fixtures: instructions.json
- Docs: https://docs.phoenix.trade (llms.txt / llms-full.txt), esp.
  - /phoenix/collateral-and-accounts/accounts, /collateral
  - /phoenix/matching-engine/{matching-engine,order-types,fifo-order-book,self-trade-prevention,take-profit-stop-loss}
  - /phoenix/margin-and-risk/{mark-price,funding-rate,margin-math,liquidations,account-health}
  - /sdk/on-chain-programs, /sdk/register, /sdk/margin, /sdk/orders
- Public API: https://perp-api.phoenix.trade (/v1/view/exchange/keys, /v1/view/exchange/markets, /exchange/status, /v1/trades/{symbol}/fills)
- Program source is NOT public: https://github.com/Ellipsis-Labs/phoenix-public is a bug-bounty README only. No program IDL JSON is published; the SDK catalog says it is generated from IDLs.
- Mainnet RPC checks via https://api.mainnet-beta.solana.com (getAccountInfo, getTransaction).

## 1. Status, product, program ids

- Product: "Phoenix" perpetuals (app phoenix.trade). On-chain program is named "Eternal" in the SDK catalog ("Phoenix Eternal: Place Market Order" in logs). Announced Solana Breakpoint Dec 2025, private beta then (secondary sources: solanacompass, kucoin news, quicknode). 
- LIVE ON MAINNET (verified 2026-12-04):
  - `GET /exchange/status` → `{"active":true,"runningState":"active","gated":true,"withdrawalsAvailable":true}`. "gated" = onboarding gated (referral code or builder onboarding, see below).
  - 115 markets in `/v1/view/exchange/markets` (crypto, US equities, ETFs, FX, commodities, pre-IPO).
  - Live fills in SOL at ~$60.9 (tx 3YcBgs5U...).
- Program ids (rust/ix/src/constants.rs), all verified executable on mainnet, owner BPFLoaderUpgradeable:
  - Eternal / Phoenix perps PROD: `EtrnLzgbS7nMMy5fbD42kXiUzGg8XQzJ972Xtk1cjWih`
  - Phoenix perps BETA deployment (also on mainnet, selected by PHOENIX_ENV=beta): `phDEVv4w6BcfkLrLNeXr8HhhgQxnxziVGXpGPcaadMf`
  - Log authority PROD `GdxfTLSsdSY37G6fZoYtdGDSfgFnbT2EmRpuePZxWShS` (beta `8Q1zeC7qAPUhJ2ncHAW8N1TGcpMVDsSxdSBPLaE8G2ab`)
  - Global configuration PROD `2zskx2iyCvb6Stg7RBZkt1f6MrF4dpYtMG3yMvKwqtUZ` (owner Eternal, 2560 B) (beta `3CkM38UaZW6nyTJku4ABE5jjS5AComQErrkd55LGTfxa`)
  - Ember (USDC <-> Phoenix USDC 1:1 wrapper) `EMBERpYNE6ehWmXymZZS2skiFmCa9V5dp14e1iduM5qy`
  - Hawkeye (read-only views via return data) `RiSeVw3ZjNfsaXPRb4mgaqYaEEt41pNNJoDvVh7pgQj`
  - Flight (builder-code proxy) `F1ightu9cujFYo34k9CabifLrJT8qzfDVM2Q7BqhJn2W`
  - Flicker (TWAP) `FLickryJ5sBSyBRj7sSzMnsP93jvPxEqNKjvG49q9CEU`; Punchcard `pcWKVSdcdDUKabPz4pVfaQ2jMod1kWv3LqeQivjKXiF` (catalog only, not checked)
- Devnet: neither EtrnLz... nor phDEVv... exists on devnet (getAccountInfo null). Local testing is LiteSVM fixtures (`phoenix-rise-litesvm-test`).
- Distinct from Phoenix SPOT (`PhoeNiXZ8ByJGLkxNfZRnkUfjvmuYqLR89jjFHGqdXY`, github.com/Ellipsis-Labs/phoenix-v1, executable on mainnet): spot is a per-market CLOB with seats, base/quote vaults per market, token settlement. Perps is a separate program with one global exchange state, USDC-only settlement, positions not tokens.

### Exchange keys (live `/v1/view/exchange/keys`)
- canonicalMint (Phoenix USDC) `PhUsd11YkbjSaWjFncfAAmatntsjx3MgDR9B6g1ks3A`; wallet USDC `EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v`
- globalVault `csZXgw2G58hbiWc9ndxaxrQVYVvqdXgQzYLuznEzHJu` = PDA ["vault", canonical_mint] (verified with solana CLI)
- perpAssetMap `2nHGAaEw3D5dd4hVueaUNoygkQFmoeKqRQWnSPqSMFUC` (1,622,064 B, the market registry + oracle/mark/funding state for all markets)
- globalTraderIndex `[HCrPXLByGqRh2szQi3gj7oRdRVBNi1gccAyn4CQCT3HK]` = PDA ["global_trader_index", u16le 0] (28,704 B)
- activeTraderBuffer `[2U32rSzzrQS3eVmGHsnbw5kcqKF3wQXpHGd3hMq5YJok]` = PDA ["active_trader_buffer", u16le 0] (89,856 B)
- withdrawQueue `3c3NTwpg7yW91FxijkHBXwVH1xUifun3Z8TC5eW5Si3K` (213,136 B)
- authorities: root GPgADQrh..., risk/market/oracle 8wTcJdg4..., adl pDCif8ci..., cancel DKkunAPf..., backstop GF1sYSqq...
- SOL market: asset_id 0, orderbook/market `71Si24E4uc3oCaPbPZTozC1ptSNNqygjjebxSmErSsC2` (1,185,216 B), spline collection `EVhkquLbfm5rDRXtZu9FoyDSXX5mYq2EYU6yD8zfKEqM` = PDA ["spline", market] (10,800 B, verified). BTC asset 1 `AXFz1Muz...`, ETH asset 2 `9u7aqptd...`.

## 2. Account model

- Wallet `authority` → trader PDA `["trader", authority, [pda_index u8, subaccount_index u8]]` (rust/accounts/src/pda.rs; verified: authority BdHBxJjF... → CrhWhzxE... with [0,0]).
  - pda_index ("portfolio_index") = independent margin portfolio; subaccount_index 0 = cross account, 1..=N isolated subaccount (one isolated position each).
  - `position_authority` (stored in trader header) can trade but cannot withdraw/deposit.
  - Limits: cross account ≤128 positions (`max_positions` 32..128 at registration), ≤64 resting bids + ≤64 resting asks per market.
- NO seats. Instead: RegisterTrader creates the PDA, then capabilities must be granted (`set_trader_capabilities_delegated` / "OnboardTraderDelegated") using a Phoenix-issued permission account and onboarder signature, via referral (`/v1/referral/activate-tx`, API co-signs) or builder flow (`/v1/exchange/build-register-ixs` + `/v1/exchange/send-register-ixs`, API co-signs). The exchange reports `gated: true`. So the protocol, not a market authority per market, gates who can trade; an unactivated trader cannot place orders (capability flags).
- Capability flags (TraderState.flags u32): HOT=1<<0, CAN_PLACE_LIMIT=1<<1, CAN_PLACE_MARKET=1<<2, CAN_RISK_INCREASE=1<<3, CAN_DEPOSIT=1<<4, CAN_WITHDRAW=1<<5. Resting limit orders require HOT (a cold trader with CAN_PLACE_LIMIT is activated into the hot index on placement: "via_cold_activation").
- Hot/cold state (important): hot traders' authoritative collateral/positions live in two GLOBAL accounts, the Global Trader Index (GTI: red-black/ordered tree keyed by trader pubkey → TraderState 16 B) and Active Trader Buffer (ATB: tree keyed by (gti node u32, asset_id u32) → 64 B ActiveTraderPosition with order-list heads and resting-size totals). Cold traders' state is in the trader account. The trader header copy is stale while hot. Live: GTI holds 178 traders, ATB 891 entries, 1 arena each. Arena count can grow via `InitializeArena` (admin); every order/deposit/withdraw ix passes ALL GTI and ATB arena accounts.
- Collateral: USDC only for PnL/funding/fees (via Ember wrap to PhUSD). Native SOL and cbBTC are additional spot collateral with 80% margin weight. Withdrawals have a global budget (2,000,000 USDC max, +450 USDC/slot) and a FIFO withdraw queue; 0.50 USDC immediate fee.
- Liquidity: FIFO CLOB (orderbook account per market, 8192 orders per side) PLUS "splines" (parametric maker quotes by authorized spline traders, stored in spline collection per market). Matching is over the combined book; spline wins ties at equal price.
- Pricing: no Pyth/Switchboard accounts passed. Oracle prices are PUSHED into PerpAssetMap by authorized oracle signers (`UpdateOraclePricesWithOrdering`; MarkPrice.oracle_data[5] holds signer pubkeys, live SOL: FfVWtidf..., HBZtx2DH..., DkcfmHmw..., CHA5V5cm..., ADe8ZhhF..., all system-owned wallets). Mark = median(adjusted oracle spot w/ EMA basis, book price = median(bid, ask, last trade), weighted median of external perp prices). External data providers: UNVERIFIED.
- Sequence numbers: every account header has `SequenceNumber {sequence_number u64, last_update_slot u64}`; orderbook has `order_sequence_number` (order ids are (price_in_ticks, order_sequence_number)) and `trade_sequence_number`. Position entries carry `position_sequence_number` u8 (stop-losses are invalidated if it changes). Splines carry caller-supplied price/parameter sequence numbers.
- Keepers/cranks: oracle push (oracle authority), `UncrossCrank` (spline/book uncross), `ExecuteConditionalOrders`/`ExecuteStopLoss` (TP/SL triggers), `ConsumeWithdrawQueue`, `ClearExpiredOrders`, isolated collateral sweep, liquidation (`LiquidateViaMarketOrder`, `LiquidationTransfer` backstop, `CloseMatchedPositions` ADL). Whether liquidation is permissionless: UNVERIFIED (ADL/backstop have dedicated authorities).
- Funding: hourly interval (3600 s), 8 h period, per-market cumulative accumulator in PerpAssetMap; per-position snapshot in position entry; settled lazily when the trader is touched. No standalone settle/claim instruction for users.
- Fills are SYNCHRONOUS and atomic inside PlaceMarketOrder/PlaceLimitOrder (crankless, like spot). Verified with tx 3YcBgs5U... (PlaceMarketOrder, 10 accounts, 377,575 CU, fills logged via self-CPI). Only TP/SL triggers, TWAP (Flicker), withdraw queue are async.

## 3. Instructions (discriminator = sha256("global:<snake_name>")[..8], Anchor-style; Borsh args)

Common account prefix ("LogAccountGroup"): [0] Eternal program (ro), [1] log authority (ro). Then:

### Market actions (PlaceMarketOrder, PlaceLimitOrder, PlaceMultiLimitOrder(V2), CancelAll, CancelUpTo, CancelOrdersById)
Accounts (rust/ix/src/limit_order.rs build_accounts; verified identical in live tx):
2 global_config (W), 3 trader/position authority (S, ro), 4 trader PDA (W), 5 perp_asset_map (W), 6..6+g GTI arenas (W, all), then ATB arenas (W, all), then orderbook (W), spline_collection (W).
- Delegated variant PlaceMarketOrderDelegated: inserts permission account (W) after signer.
- FIXED given (market, trader) plus the GTI/ATB arena list. No per-position remaining accounts, no oracle accounts, no free-slot lookup. Arena list = PDAs index 0..num_arenas-1, count stored in GTI/ATB header superblock (num_arenas u16 at byte 52). Currently 1 each.
- Static recipe: possible (10 accounts today). Risk: if Phoenix adds an arena the recipe breaks (program rejects incomplete set — likely, UNVERIFIED) until updated; a builder program can read num_arenas.

Instruction data:
- PlaceLimitOrder `6cb021ba92e501c5` + Borsh `OrderPacketKind` enum:
  - variant 0 PostOnly { side u8 (0 Bid,1 Ask), price_in_ticks u64, num_base_lots u64, client_order_id [u8;16], slide bool, last_valid_slot Option<u64>, order_flags u8 (0 None, 128 ReduceOnly), cancel_existing bool }
  - variant 1 Limit { side, price_in_ticks u64, num_base_lots u64, self_trade_behavior u8 (0 Abort, 1 CancelProvide, 2 DecrementTake), match_limit Option<u64>, client_order_id [u8;16], last_valid_slot Option<u64>, order_flags u8, cancel_existing bool }
  - max data 63 B.
- PlaceMarketOrder `5a76c0fcc0632791` + variant 2 ImmediateOrCancel { side, price_in_ticks Option<u64> (worst price), num_base_lots u64, num_quote_lots Option<u64>, min_base_lots_to_fill u64, min_quote_lots_to_fill u64, self_trade_behavior, match_limit Option<u64>, client_order_id [u8;16], last_valid_slot Option<u64>, order_flags u8, cancel_existing bool }. max 89 B. FOK = IOC with min_base/min_quote = size (error OrderIocMinimumNotMet 24578).
- PlaceMultiLimitOrder `ecd0ddac8de28154` {bids Vec<CondensedOrder{price,size,last_valid_slot Option}>, asks, client_order_id Option<[u8;16]>, slide bool}; V2 `406f28d202b126b2` per-order flags (slide=1, reduce_only=2) + scale_set_id u8. Post-only only.
- CancelOrdersById `eacc7e5ede168d18` + Vec<CancelId{node_pointer u32 (0 = search), order_id{price_in_ticks u64, order_sequence_number u64}}>.
- CancelUpTo `1ad1f4fd3bafe336` {side, num_orders_to_cancel Option<u64>, tick_limit Option<u64>}.
- CancelAll `62bf4bdc732847ed` (no args, one market). CancelAllPlusConditional also cancels TP/SL.
- NO cancel-by-client-order-id: client_order_id is not stored in the resting order (only in events). NO modify/replace instruction; `cancel_existing` flag lets an order cancel conflicting resting orders instead of failing margin. Replace = cancel + place in one tx.
- Close position: no dedicated ix. Use PlaceMarketOrder opposite side, size = |position|, order_flags ReduceOnly. (Isolated: also TransferCollateralChildToParent / sweep). `WithdrawToTargetLeverage` exists (args in fixture: u64).
- Settle PnL/funding: none for users; realized on trade, funding on touch.

### Trader lifecycle / collateral
- RegisterTrader `4bf3e0a701053320` {max_positions u64, trader_preference_bits u32, trader_pda_index u8, subaccount_index u8} (18 B). Accounts: program, log auth, global_config (ro), payer (W,S), trader authority (ro), trader PDA (W), system program. Fixed.
- SetTraderCapabilitiesDelegated / OnboardTraderDelegated `cfaa111535235897` + Vec<{target u8, enable bool}>. Accounts: program, log auth, global_config (ro), authority (S), permission account (W, PDA ["permission", permission_authority, delegated_key]), trader PDA (W), GTI.., ATB... Requires Phoenix permission/onboarder; not self-serve on-chain.
- DepositFunds `ca2734d33514fa58` {amount u64} (quote lots = USDC base units). Accounts: program, log auth, global_config (W), trader authority (S), trader PhUSD token account (W), trader PDA (W), global_vault (W), token program, GTI.. (W), ATB.. (W), [optional permission account]. Preceded by Ember deposit (USDC→PhUSD) `f223c68952e1f2b6` {amount}. Fixed.
- WithdrawFunds `f1241d6fd01f68d9` {amount u64}. Accounts: program, log auth, global_config (W), authority (S), trader PDA (W), perp_asset_map (W), global_vault (W), trader PhUSD ATA (W), token program, GTI.., ATB.., withdraw_queue (W). Fixed. May be queued (not immediate) when the global budget is insufficient → a token-inflow postcondition can fail if queued. Then Ember withdraw `b712469c946da122`.
- TransferCollateral `9da33f1bf248fb61` {amount}; TransferCollateralChildToParent; SyncParentToChild (isolated flows).
- Stop loss / conditionals: PlaceStopLoss {trigger_price, execution_price, trade_side, execution_direction, order_kind} (35 B) with stop-loss PDA ["stoploss", trader, asset_id u64le] (created, rent from funder); conditional orders PDA ["conditional_orders", trader]. Executed by keepers.
- Flight: ProxyInstruction `189a38686a082307` + inner Eternal ix bytes, routes through Flight program for builder fees.

## 4. Verifiable state after the instruction

Return data (only when invoked by CPI per docs; top-level tx 3YcBgs5U... had no returnData): `MatchingEngineCPIResponse` 64 B Pod: order_id {price_in_ticks u64 @0, order_sequence_number u64 @8} (zero = none rested), num_quote_lots_in @16, num_base_lots_in @24, num_quote_lots_out @32, num_base_lots_out @40, num_quote_lots_posted @48, num_base_lots_posted @56 (rust/ix/src/return_data.rs).

Events: self-CPI `LogEventLengths` (`f70786cbb5479947`) + `Log` (`8de6d6f209d1cfaa`) instruction data, signed by log authority; decode with phoenix-rise-events. Events include OrderPlacedEvent {order_id u32, order_flags, order_sequence_number, client_order_id [16], price Ticks, quantity SignedBaseLots, last_valid_slot, initial_slot}, OrderFilledEvent {order_sequence_number, side, price, base_lots_filled, quote_lots_filled, quantity_remaining, maker, maker_fee_rate, maker positions...}, SplineFilledEvent, TradeSummaryEvent {trader, trade_sequence_number, side, base_lots_filled, quote_lots_filled, fee_in_quote_lots, base_lot_position, virtual_quote_lot_position, quote_lot_collateral, cumulative_funding_snapshot}, OrderRejectedEvent, OrderResidualDiscardedEvent, MarketSummaryEvent {open_interest, mark_price, spot_price}. Header MarketEventHeader {sequence_number, asset_symbol, asset_id, tick_size, base_lot_decimals, signer, trader_account}.

### Trader account (cold source of truth) — rust/accounts/src/trader/mod.rs; offsets computed from repr(C) and verified on live account CrhWhzxE... (5360 B = 240 + 128*40)
| off | field | type |
| 0 | discriminant | u64 |
| 8 | sequence_number.sequence_number | u64 |
| 16 | sequence_number.last_update_slot | u64 |
| 24 | key (trader PDA) | [u8;32] |
| 56 | authority | [u8;32] |
| 88 | trader_state.quote_lot_collateral | i64 (USDC base units) |
| 96 | trader_state.flags | u32 capability bits |
| 101 | global_position_sequence_number | u8 |
| 102/103 | maker/taker fee override multiplier | i8 |
| 112 | max_positions | u32 |
| 116 | trader_preference_bits | u32 |
| 120 | position_authority | [u8;32] |
| 152 | num_markets_with_splines | u16 |
| 154 | trader_pda_index | u8 |
| 155 | trader_subaccount_index | u8 |
| 156 | funding_key | [u8;32] |
| 192 | last_deposit_slot | u64 |
| 200 | conditional_order_bits | [u8;24] |
| 224 | position map len | u64 |
| 232 | position map capacity | u64 |
| 240 + 40*i | entry: asset_id u64 (+0; low u32 = asset index; 0xFFFE_xxxx spot, 0xFFFF_0001 locked deposit), base_lot_position i64 (+8, sign = side), virtual_quote_lot_position i64 (+16), cumulative_funding_snapshot i64 (+24), position_sequence_number u8 (+32), accumulated_funding_for_active_position i56 (+33..40) |
- Entries are unsorted (linear scan ≤128). Live sample: entry asset 0x4c (DELL) base 7, vq -2,476,600, funding snapshot 16457 = market cumulativeFundingRate.
- Entry price (quote lots per base lot) = -virtual_quote_lot_position / base_lot_position. uPnL = base * mark_quote_lots_per_base_lot + virtual_quote (sign convention inferred; Hawkeye ViewAssetReturn gives entry_price and uPnL authoritatively).
- Resting orders are NOT in the trader account.

### GTI / ATB (hot source of truth): multi-arena sorted trees; header 48 B (discriminant, SequenceNumber, num_additional_nodes u32) + superblock 32 B (size u32 @48, num_arenas u16 @52, num_active_arenas u16 @54, nodes_per_arena u32 @56, ...). GTI value = TraderState (16 B: collateral i64, flags u32, ...). ATB value = ActiveTraderPositionRaw 64 B: TraderPosition (32 B) + lowest_ask u32, ask_orders_head u32, highest_bid u32, bid_orders_head u32, total_non_reduce_only_ask_base_lots u32, total_reduce_only_ask_base_lots u32, total_non_reduce_only_bid_base_lots u32, total_reduce_only_bid_base_lots u32. Lookup is a tree search, not a fixed offset. Node layout of the tree: rust/accounts/src/multi_arena_tree.rs (not transcribed).

### Orderbook (market) account — rust/accounts/src/orderbook; size 1,185,216 B verified = 5504 header + 2 × 589,856 side
- OrderbookHeader 5504 B: discriminant u64, market_status u8, base_lots_decimals i8, sequence_number, asset_id u32, asset_symbol [16], tick_size_in_quote_lots_per_base_lot u64, order_sequence_number SequenceNumber, trade_sequence_number SequenceNumber, default_taker_fee_micro u32, default_maker_fee_micro i32, total fees, trade_list CircBuf (64 × TradeEvent 80 B).
- Each side = StaticOrderedListMap: header 16 B {head u32, tail u32, pad} + allocator 16 B {size u64, bump u32, free_head u32} + 8192 nodes × 72 B. Bids side starts at 5504, asks at 5504+589,856. Node i (1-based) at side + 32 + (i-1)*72: registers [u32;2] (prev/next in price order) @0, key FIFOOrderId {price_in_ticks u64 @8, order_sequence_number u64 @16}, value FIFORestingOrder 48 B @24: trader_position_id {gti_trader_node u32 @24, asset_id u32 @28}, initial_trade_size u64 @32, num_base_lots_remaining u64 @40, order_flags u8 @48 (reduce_only 1<<7, stop_loss 1<<6, conditional 1<<5), conditional idx u8 @49, expiration_offset u32 @52, initial_slot u64 @56, prev_for_trader u32 @64, next_for_trader u32 @68.
- Owner is identified by the GTI node pointer, not the pubkey. Per-trader order lists are linked through prev/next with heads in the ATB entry. No client_order_id stored.

### PerpAssetMap (market registry) `2nHGAaEw...` — header 48 B {discriminant, SequenceNumber, num_assets u16 @24, slots_used u32 @32, tombstones u32 @36, capacity u64 @40}; entries at E = 48 + slot*1584 (capacity 1024), slot != asset_id in general. Verified on SOL slot 0:
- E+0 symbol [u8;16] ("SOL")
- E+16 price_sequence_number (u64, slot)
- E+32 mark price slot u64, E+40 mark price ticks u64 (SOL 6090 = $60.90; quote lots per base lot = ticks × tick_size)
- E+624 oracle_data[5] {oracle_pubkey [32], divergence_score u8, pad} (pushing signers)
- E+920 static_market_params: market_account [32] (orderbook), E+952 tick_size u64, E+960 asset_id low u16, E+962 base_lot_decimals i8, E+964 asset_id high u16
- E+1032 risk_params (leverage_tiers[4] {upper_bound_size u64, max_leverage, limit_order_risk_factor}, upnl risk factor, max_liquidation_size, transfer fee tiers, risk_factors [u16;3] (maintenance, backstop, high-risk bps), cancel_order_risk_factor, ... liquidation_fee_bps)
- E+1296 funding_accumulator: acc @+0, last_diff @+16, cumulative_funding_rate i64 @E+1328, start_interval_timestamp @E+1336, last_funding_update_timestamp @E+1344, funding_interval_seconds @E+1352, funding_period_seconds @E+1360, max_funding_rate @E+1368 (verified 51678/1796418000/3600/28800/1468 vs API)
- E+1440 open_interest u64, E+1448 open_interest_cap u64, E+1456 finalized_mark_price.
- Quote mint is global (PhUSD), not per market. Spot collateral collections share the map under variant byte E+1583 = 1.

### Enforced on-chain by place-order (error catalog rust/ix/src/diagnostics/catalog.rs)
- worst price: IOC `price_in_ticks` cap (documented "optional price cap"); execution price band OrderOutsideExecutionPriceBand 24589, OrderPriceOutsideAllowedBand 24582.
- FOK minimum: OrderIocMinimumNotMet 24578.
- reduce-only: OrderReduceOnlyViolation 24580, OrderReduceOnlyIncreaseExposure 24588.
- margin: MarginInsufficient 20481, MarginInvalidStateChange 20482 (initial margin incl. resting-order margin is checked on place).
- expiry: OrderInvalidExpiry 24583 (last_valid_slot); self-trade OrderSelfTradeAbort 24585; post-only cross reject 24577; OI cap 24581; per-side order cap 24579.

## 5. Leverage, margin, liquidation price
- Initial margin per market = |size| × mark / max_leverage(tier by size) + max(ΔM_bid, ΔM_ask) × limit_order_risk_factor. Maintenance = initial × maintenance factor (live 50%), backstop 20%, high-risk 10%, cancel 70–75%.
- Effective collateral = USDC + 0.8×spot + discounted +uPnL + −uPnL + unsettled funding.
- Margin checks are on-chain in Eternal. Liquidation PRICE is not stored; computed by:
  - On-chain/simulate: Hawkeye `view_liquidation_price` (returns ViewLiquidationPriceReturn {asset_id, status, side, liquidation_price_ticks, mark_price_ticks, entry_price, effective_collateral, maintenance_margin}); also `view_margin` (ViewMarginReturn: collateral, effective, free, withdrawable, initial/maintenance/cancel/backstop/high-risk margin, uPnL, unsettled funding, risk_tier, is_liquidatable), `view_margin_for_asset`, `view_bbo`, `view_funding`, `view_order_quote`. Typed Pinocchio CPI exists for ViewMargin. Accounts: Hawkeye program, Eternal program, global_config, GTI.., ATB.., perp_asset_map, trader.
  - SDK: TS `calculateLiquidationPriceUsd`, `computeMarketLiquidationPriceFromMargin`, `computeTraderLiquidationPricesFromMargin` (ts/src/margin/liquidation.ts); Rust `phoenix_rise_math::portfolio::{calculate_liquidation_price_usd, static_liquidation_price_ticks, projected_liquidation_price}`. Docs formula: C + U_other + q(P − P_entry) = M_other + f_maint |q| P / L.

## Extra read-side answers (wallet portfolio view, getMultipleAccounts only)
A. Trader accounts from owner: PDA ["trader", owner, [pda_index, subaccount_index]] under EtrnLz.... Default (0,0). Isolated subaccounts (0,1..) and other portfolios (1..,*) are not enumerable without a guess range or the API (`/v1/trader/state/{authority}`); no on-chain per-owner index. A wallet can batch-probe (0,0..k).
B. Positions: inline in the trader account position map (max = max_positions ≤128, 40 B entries @240) for cold traders; for hot traders in ATB (global tree). Must also read GTI to decide hot/cold (flags HOT bit in GTI TraderState). Fields per entry as above; collateral is per account (quote_lot_collateral i64 @88 or GTI). Funding owed = (market cumulative_funding_rate − entry cumulative_funding_snapshot) × base_lots (sign convention UNVERIFIED) + accumulated_funding_for_active_position. Simplest exact path: simulate Hawkeye view_margin / view_margin_for_asset.
C. Open orders: only in the market orderbook account (1.18 MB each), owned by GTI node pointer; per-trader linked lists with heads in ATB. Totals per side are mirrored in ATB. Fields: side (which tree), price (key), remaining/initial size, flags, initial_slot, expiration offset; NO client order id. A wallet must read ATB + GTI + orderbook, or use the API.
D. Mark price: internal, pushed by Phoenix oracle signers into PerpAssetMap (no Pyth/Switchboard account). Mark = median(adjusted oracle spot, book mid/last, external perp median). Funding accumulator at E+1296 (cumulative_funding_rate @E+1328).
E. Account-level values: not stored; Hawkeye view_margin returns all of them (simulate-able, CPI-able). SDK margin calculators as above.
F. Market list: PerpAssetMap `2nHGAaEw...` (layout above); also `/v1/view/exchange/markets`.
