// Writes the fixtures of the stake-builder tests from mainnet: the Stake program, a vote account,
// and the stake config account. Run it from this directory:
//
//   node dump.mjs [rpc]
//
// The tests read `accounts.json` and `stake.so`. `stake.so` is the mainnet Stake program. It stays
// out of git, and `just fetch-programs` in `intents` fetches it. After a new dump, pin its new hash
// in `intents/programs/tools/fixture-programs.json`.

import { rpcClient } from "../../../e2e/surfnet.mjs";
import { fixtureEntry, MAINNET_RPC, mainnetReader, requireAccounts, writeFixture } from "../../tools/mainnet-fixtures.mjs";

const { accounts, program } = mainnetReader(rpcClient(process.argv[2] ?? MAINNET_RPC));

const STAKE = "Stake11111111111111111111111111111111111111";
const ADDRESSES = [
  // The vote account of a mainnet validator.
  "CertusDeBmqN8ZawdkxK5kFGMwBXdudvWHYwtNgNhvLu",
  "StakeConfig11111111111111111111111111111111",
];

const fetched = await accounts(ADDRESSES);
requireAccounts(ADDRESSES, fetched);

writeFixture("accounts.json", ADDRESSES.map((pubkey, index) => fixtureEntry(pubkey, fetched[index])));
await program(STAKE, "stake.so");
console.log(`wrote ${ADDRESSES.length} accounts and stake.so`);
