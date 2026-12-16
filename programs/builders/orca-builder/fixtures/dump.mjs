// Writes the fixtures of the orca-builder tests from mainnet: the Whirlpool program, and the
// accounts of one pool at one slot. Run it from this directory:
//
//   node dump.mjs [pool] [rpc] [file]
//
// The tests read `accounts.json` for the USDC/USDT pool, `sol-accounts.json` for the SOL/USDC pool,
// and `whirlpool.so`. The route tests read `devnet-75cF-accounts.json` and `devnet-5GPC-accounts.json`,
// which a dump with the devnet RPC writes. A dump to another file than `accounts.json` leaves the program as it is. Every account except the program is read in
// one `getMultipleAccounts` call, so the accounts and the clock are of one slot. A tick array that
// nobody created is left out, as the chain holds none.
//
// `whirlpool.so` is the Orca mainnet program, under Orca's license. It stays out of git, and
// `just fetch-programs` in the repository root fetches it. After a new dump, pin its new hash in
// `programs/tools/fixture-programs.json`.

import { base58, fromBase58, rpcClient } from "../../../../e2e/surfnet.mjs";
import { findProgramAddress } from "../../../tools/anchor-idl.mjs";
import { address, fixtureEntry, MAINNET_RPC, mainnetReader, writeFixture } from "../../../tools/mainnet-fixtures.mjs";

const POOL = process.argv[2] ?? "4fuUiYxTQ6QCrdSq9ouBYcTM7bqSwYTSyLueGZLTy4T4";
const { accounts, program } = mainnetReader(rpcClient(process.argv[3] ?? MAINNET_RPC));

const WHIRLPOOL = "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc";
const CLOCK = "SysvarC1ock11111111111111111111111111111111";
const TICK_ARRAY_SIZE = 88;

// The offsets in the pool data, the 8-byte discriminator included.
const TICK_SPACING = 41;
const TICK_CURRENT_INDEX = 81;
const [MINT_A, VAULT_A, MINT_B, VAULT_B] = [101, 133, 181, 213];

const [pool] = await accounts([POOL]);
const span = pool.bytes.readUInt16LE(TICK_SPACING) * TICK_ARRAY_SIZE;
const base = Math.floor(pool.bytes.readInt32LE(TICK_CURRENT_INDEX) / span) * span;
const programAddress = (seeds) => base58(findProgramAddress(seeds, fromBase58(WHIRLPOOL)));
const tickArrays = [-3, -2, -1, 0, 1, 2, 3].map((offset) =>
  programAddress([Buffer.from("tick_array"), fromBase58(POOL), Buffer.from(String(base + offset * span))]),
);

const addresses = [
  CLOCK,
  POOL,
  ...[MINT_A, VAULT_A, MINT_B, VAULT_B].map((offset) => address(pool.bytes, offset)),
  ...tickArrays,
  programAddress([Buffer.from("oracle"), fromBase58(POOL)]),
];
const fetched = await accounts(addresses);
const fixture = addresses
  .map((pubkey, index) => ({ pubkey, account: fetched[index] }))
  .filter((entry) => entry.account !== null)
  .map(({ pubkey, account }) => fixtureEntry(pubkey, account));

const file = process.argv[4] ?? "accounts.json";
writeFixture(file, fixture);

if (file === "accounts.json") await program(WHIRLPOOL, "whirlpool.so");

console.log(`wrote ${fixture.length} accounts of ${POOL}`);
