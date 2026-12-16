// Writes the fixtures of the stake-builder tests. Run it from this directory:
//
//   node dump.mjs [mainnet rpc] [devnet rpc]
//
// From mainnet: the Stake program, the SPL stake pool program, a vote account, and the stake config
// account, in `stake.so`, `stake_pool.so` and `accounts.json`. From devnet: Jito's stake pool at one
// slot, in `pool-accounts.json`. One transaction holds the epoch update of its validator list, and
// not that of mainnet's.
//
// The validator list keeps its header and the entries in use, which is all that the stake pool
// program reads. The rest of the 730 KB account is zeros.
//
// The programs stay out of git, and `just fetch-programs` in the repository root fetches them.
// After a new dump, pin each new hash in `programs/tools/fixture-programs.json`.

import { base58, fromBase58, rpcClient } from "../../../../e2e/surfnet.mjs";
import { findProgramAddress } from "../../../tools/anchor-idl.mjs";
import { fixtureEntry, MAINNET_RPC, mainnetReader, requireAccounts, writeFixture } from "../../../tools/mainnet-fixtures.mjs";

const DEVNET_RPC = "https://api.devnet.solana.com";
const mainnet = mainnetReader(rpcClient(process.argv[2] ?? MAINNET_RPC));
const devnet = mainnetReader(rpcClient(process.argv[3] ?? DEVNET_RPC));

const STAKE = "Stake11111111111111111111111111111111111111";
const STAKE_POOL = "SPoo1Ku8WFXoNDMHPsrGSTSG1Y47rzgn41SLUNakuHy";
const JITO_POOL = "Jito4APyf642JPZPx3hGc6WWJ8zPKtRbRs4P815Awbb";
const ADDRESSES = [
  // The vote account of a mainnet validator.
  "CertusDeBmqN8ZawdkxK5kFGMwBXdudvWHYwtNgNhvLu",
  "StakeConfig11111111111111111111111111111111",
];

// The offsets in `StakePool` of the validator list, the reserve, the pool mint and the manager fee
// account.
const POOL_KEYS = [98, 130, 162, 194];
// `ValidatorList` is a 9-byte header with the entry count at 5, then 73-byte entries.
const LIST_HEADER = 9;
const LIST_LEN = 5;
const ENTRY = 73;
const TRANSIENT_SEED = 24;
const VALIDATOR_SEED = 36;
const VOTE = 41;

const fetched = await mainnet.accounts(ADDRESSES);
requireAccounts(ADDRESSES, fetched);
writeFixture("accounts.json", ADDRESSES.map((pubkey, index) => fixtureEntry(pubkey, fetched[index])));
await mainnet.program(STAKE, "stake.so");
await mainnet.program(STAKE_POOL, "stake_pool.so");

const pool = fromBase58(JITO_POOL);
const program = fromBase58(STAKE_POOL);
const [poolAccount] = await devnet.accounts([JITO_POOL]);
const poolKeys = POOL_KEYS.map((offset) => base58(poolAccount.bytes.subarray(offset, offset + 32)));
const [list] = await devnet.accounts([poolKeys[0]]);
const entries = Array.from({ length: list.bytes.readUInt32LE(LIST_LEN) }, (_, index) =>
  list.bytes.subarray(LIST_HEADER + index * ENTRY, LIST_HEADER + (index + 1) * ENTRY),
);

const stakeAccounts = entries.flatMap((entry) => {
  const vote = entry.subarray(VOTE, VOTE + 32);
  const validatorSeed = entry.subarray(VALIDATOR_SEED, VALIDATOR_SEED + 4);
  const suffix = entry.readUInt32LE(VALIDATOR_SEED) === 0 ? [] : [validatorSeed];
  const transientSeed = entry.subarray(TRANSIENT_SEED, TRANSIENT_SEED + 8);

  return [
    findProgramAddress([vote, pool, ...suffix], program),
    findProgramAddress([Buffer.from("transient"), vote, pool, transientSeed], program),
  ].map(base58);
});

const addresses = [JITO_POOL, ...poolKeys, ...stakeAccounts];
const pooled = await devnet.accounts(addresses);
requireAccounts([JITO_POOL, ...poolKeys], pooled);

const kept = addresses.flatMap((pubkey, index) => {
  const account = pooled[index];
  if (account === null) return [];
  if (pubkey !== poolKeys[0]) return [fixtureEntry(pubkey, account)];

  const used = account.bytes.subarray(0, LIST_HEADER + entries.length * ENTRY);
  return [fixtureEntry(pubkey, { ...account, data: [used.toString("base64"), "base64"], space: used.length })];
});

writeFixture("pool-accounts.json", kept);
console.log(`wrote ${ADDRESSES.length} accounts, stake.so, stake_pool.so, and ${kept.length} pool accounts`);
