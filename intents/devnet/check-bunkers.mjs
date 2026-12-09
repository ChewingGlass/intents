// Reports the layout of every bunker account on devnet, and the `bunker` registry organization, and
// fails on a finding:
//
//     node devnet/check-bunkers.mjs [--doppler]
//
// A finding is a `BunkerV2`, a bunker in the layout before create-key addresses, a `BunkerV1` that
// does not parse, an old bunker whose entries permit an admin intent that its mode did not allow,
// or a `bunker` organization whose authority is not the bunker program's upgrade authority. The
// migration keeps an old bunker's entries, so such an entry widens what its owner can change. The
// RPC comes from `scripts/rpc.mjs`. The script sends nothing.

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC client.
import { rpcClient } from "../e2e/surfnet.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { redactor, resolveRpc } from "../scripts/rpc.mjs";
import {
  accountsWith,
  BUNKER_PROGRAM,
  BUNKER_V1,
  discriminator,
  oldBunker,
  organizationFinding,
  widenedAdminIntents,
} from "./bunker-accounts.mjs";

const BUNKER_V2 = discriminator("account:BunkerV2");
/// The bytes of a `BunkerV1` account without entries, and where its version and message age sit.
const BUNKER_V1_LEN = 412;
const VERSION_AT = 8 + 32;
const MAXIMUM_AGE_AT = 8 + 325;
const COUNT_AT = 8 + 400;
const ENTRY_LEN = 128;

const url = await resolveRpc("devnet");
const redact = redactor(url);
const rpc = rpcClient(url);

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

function bunkerFindings(current) {
  const old = current.map((bunker) => oldBunker(bunker.address, bunker.data)).filter(Boolean);
  const oldAddresses = new Set(old.map((bunker) => bunker.address));
  const invalid = current.filter(
    (bunker) => !oldAddresses.has(bunker.address) && !isBunkerV1(bunker.data)
  );
  const widened = old
    .map((bunker) => ({ bunker, intents: widenedAdminIntents(bunker) }))
    .filter(({ intents }) => intents.length > 0);

  return [
    ...old.map((bunker) => `old layout ${bunker.address}`),
    ...invalid.map((bunker) => `BunkerV1 that does not parse ${bunker.address}`),
    ...widened.map(
      ({ bunker, intents }) =>
        `${bunker.address} in mode ${bunker.mode} has entries that permit ${intents.join(", ")}`
    ),
  ];
}

try {
  const old = await accountsWith(rpc, BUNKER_PROGRAM, BUNKER_V2);
  const current = await accountsWith(rpc, BUNKER_PROGRAM, BUNKER_V1);
  const organization = await organizationFinding(rpc);
  const findings = [
    ...old.map((bunker) => `BunkerV2 ${bunker.address}`),
    ...bunkerFindings(current),
    ...(organization === undefined ? [] : [organization]),
  ];
  console.log(`${current.length} BunkerV1, ${old.length} BunkerV2`);
  for (const finding of findings) console.log(`  ${finding}`);

  if (findings.length > 0) throw new Error(`${findings.length} findings`);
} catch (error) {
  console.error(redact(error.stack ?? `${error}`));
  process.exit(1);
}
