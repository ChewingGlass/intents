// Reports the layout of every bunker account on devnet, and fails when one is not a `BunkerV1`:
//
//     node devnet/check-bunkers.mjs [--doppler]
//
// The bunker program reads only `BunkerV1`. A `BunkerV2` that remains holds funds that no instruction
// can reach. The RPC comes from `scripts/rpc.mjs`. The script sends nothing.

import { createHash } from "node:crypto";

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC client.
import { base58, rpcClient } from "../e2e/surfnet.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { redactor, resolveRpc } from "../scripts/rpc.mjs";

// biome-ignore lint/security/noSecrets: The value is the bunker program's public address.
const BUNKER_PROGRAM = "BunkZidGvKuTyPBG1CuTURiA22ExLEb8y54HnK9zpnB3";
const discriminator = (name) => createHash("sha256").update(name).digest().subarray(0, 8);
const BUNKER_V2 = discriminator("account:BunkerV2");
const BUNKER_V1 = discriminator("account:BunkerV1");
/// The bytes of a `BunkerV1` account without entries, and where its version and message age sit.
const BUNKER_V1_LEN = 412;
const VERSION_AT = 8 + 32;
const MAXIMUM_AGE_AT = 8 + 325;
const COUNT_AT = 8 + 400;
const ENTRY_LEN = 128;

const url = await resolveRpc("devnet");
const redact = redactor(url);
const rpc = rpcClient(url);

/// The bunker program's accounts whose data starts with `prefix`.
async function accountsWith(prefix) {
  const filter = { memcmp: { offset: 0, bytes: base58(prefix) } };
  const found = await rpc("getProgramAccounts", [
    BUNKER_PROGRAM,
    { encoding: "base64", filters: [filter] },
  ]);

  return found.map(({ pubkey, account }) => ({
    address: pubkey,
    data: Buffer.from(account.data[0], "base64"),
  }));
}

/// Whether `data` is a `BunkerV1` whose length holds exactly its entries.
function isBunkerV1(data) {
  if (data.length < BUNKER_V1_LEN || data[VERSION_AT] !== 1) return false;

  const age = data.readUInt32LE(MAXIMUM_AGE_AT);
  return (
    age >= 120 &&
    age <= 30 * 24 * 60 * 60 &&
    data.length === BUNKER_V1_LEN + data.readUInt32LE(COUNT_AT) * ENTRY_LEN
  );
}

try {
  const old = await accountsWith(BUNKER_V2);
  const current = await accountsWith(BUNKER_V1);
  const invalid = current.filter((bunker) => !isBunkerV1(bunker.data));
  console.log(`${current.length} BunkerV1, ${old.length} BunkerV2`);
  for (const bunker of old) console.log(`  BunkerV2 ${bunker.address}`);
  for (const bunker of invalid) console.log(`  BunkerV1 that does not parse ${bunker.address}`);

  if (old.length > 0 || invalid.length > 0) throw new Error("a bunker account is not a BunkerV1");
} catch (error) {
  console.error(redact(error.stack ?? `${error}`));
  process.exit(1);
}
