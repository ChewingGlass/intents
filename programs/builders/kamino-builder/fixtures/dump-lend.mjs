// Writes the klend reserve fixture of the kamino-builder tests from mainnet: one reserve, its
// lending market, its mints, its liquidity supply, and its Scope prices, at one slot. Run it from
// this directory:
//
//   node dump-lend.mjs [reserve] [rpc] [file]
//
// The tests read `lend-accounts.json` for the USDC reserve, `lend-sol-accounts.json` for the SOL
// reserve, and `klend.so`, which `dump.mjs` writes. Every account but
// the reserve is read in one `getMultipleAccounts` call with the clock. The oracle is the Scope
// prices account that the reserve names, so `refresh_reserve` reads fresh prices at the fixture's
// clock. Since klend 1.29.0 the refresh reads no other oracle.

import { rpcClient } from "../../../../e2e/surfnet.mjs";
import { address, fixtureEntry, MAINNET_RPC, mainnetReader, writeFixture } from "../../../tools/mainnet-fixtures.mjs";

const RESERVE = process.argv[2] ?? "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";
const { accounts } = mainnetReader(rpcClient(process.argv[3] ?? MAINNET_RPC));

const CLOCK = "SysvarC1ock11111111111111111111111111111111";
const UNUSED_ORACLES = new Set(["11111111111111111111111111111111", "nu11111111111111111111111111111111111111111"]);

// The offsets in the reserve data, the 8-byte discriminator included.
const [LENDING_MARKET, LIQUIDITY_MINT, LIQUIDITY_SUPPLY, COLLATERAL_MINT] = [32, 128, 160, 2560];
const SCOPE_PRICES = 5112;

const [reserve] = await accounts([RESERVE]);
const oracles = [address(reserve.bytes, SCOPE_PRICES)].filter((oracle) => !UNUSED_ORACLES.has(oracle));

const addresses = [
  ...new Set([
    CLOCK,
    RESERVE,
    ...[LENDING_MARKET, LIQUIDITY_MINT, LIQUIDITY_SUPPLY, COLLATERAL_MINT].map((offset) => address(reserve.bytes, offset)),
    ...oracles,
  ]),
];
const fetched = await accounts(addresses);
const fixture = addresses
  .map((pubkey, index) => ({ pubkey, account: fetched[index] }))
  .filter((entry) => entry.account !== null)
  .map(({ pubkey, account }) => fixtureEntry(pubkey, account));

writeFixture(process.argv[4] ?? "lend-accounts.json", fixture);
console.log(`wrote ${fixture.length} accounts of ${RESERVE}`);
