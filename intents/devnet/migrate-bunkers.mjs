// Moves every `BunkerV2` account on devnet to the `BunkerV1` layout with the bunker program's
// temporary `migrate_bunker`:
//
//     node devnet/migrate-bunkers.mjs --keypair <payer> [--doppler] [--dry-run] [--batch 4]
//
// It lists the bunker program's accounts by discriminator. `--dry-run` prints each `BunkerV2`, its
// owner and the age that its wallet lookup holds, and sends nothing. Otherwise the payer, which pays
// the rent of the 72 bytes that each header gains, sends `--batch` migrations in each transaction.
// The script then reads every bunker again, and fails unless each one is a `BunkerV1`.
//
// The RPC comes from `scripts/rpc.mjs`. A migration of a bunker that is already a `BunkerV1`
// changes nothing, so the script can run again after a failure.

import { createHash, createPrivateKey, sign } from "node:crypto";
import { readFileSync } from "node:fs";
import { parseArgs } from "node:util";

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC client.
import { base58, fromBase58, rpcClient } from "../e2e/surfnet.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the PDA helper.
import { findProgramAddress } from "../programs/tools/anchor-idl.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { redactor, resolveRpc } from "../scripts/rpc.mjs";

const { values: args } = parseArgs({
  options: {
    keypair: { type: "string" },
    doppler: { type: "boolean" },
    "dry-run": { type: "boolean" },
    batch: { type: "string", default: "4" },
  },
});

// biome-ignore lint/security/noSecrets: The value is the bunker program's public address.
const BUNKER_PROGRAM = "BunkZidGvKuTyPBG1CuTURiA22ExLEb8y54HnK9zpnB3";
const SYSTEM_PROGRAM = "11111111111111111111111111111111";
const discriminator = (name) => createHash("sha256").update(name).digest().subarray(0, 8);
const BUNKER_V2 = discriminator("account:BunkerV2");
const BUNKER_V1 = discriminator("account:BunkerV1");
const WALLET_LOOKUP = discriminator("account:WalletLookupV1");
const MIGRATE_BUNKER = discriminator("global:migrate_bunker");
/// The bytes of a `BunkerV1` account without entries, and where its version and message age sit.
const BUNKER_V1_LEN = 412;
const VERSION_AT = 8 + 32;
const MAXIMUM_AGE_AT = 8 + 325;
const COUNT_AT = 8 + 400;
const ENTRY_LEN = 128;
const LOOKUP_AGE_AT = 42;

const batch = Number(args.batch);
if (!Number.isInteger(batch) || batch < 1 || batch > 6) throw new Error("--batch is 1 to 6");
if (!args["dry-run"] && !args.keypair)
  throw new Error("--keypair <payer> is required without --dry-run");

const url = await resolveRpc("devnet");
const redact = redactor(url);
const rpc = rpcClient(url);

const programAddress = (seeds) => findProgramAddress(seeds, fromBase58(BUNKER_PROGRAM));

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

/// A `BunkerV2` with its owner, its vault, its lookup's address, and the age that the lookup holds,
/// or `undefined` when it has no lookup.
function migration(bunker, lookups) {
  const owner = bunker.data.subarray(8, 40);
  const vault = programAddress([Buffer.from("vault"), owner]);
  const lookup = base58(programAddress([Buffer.from("wallet"), vault]));
  const held = lookups.get(lookup);

  return {
    bunker: bunker.address,
    owner,
    vault: base58(vault),
    lookup,
    age: held === undefined ? undefined : held.data.readUInt32LE(LOOKUP_AGE_AT),
  };
}

/// Whether `data` is a `BunkerV1` whose length holds exactly its entries.
function isBunkerV1(data) {
  if (
    data.length < BUNKER_V1_LEN ||
    !data.subarray(0, 8).equals(BUNKER_V1) ||
    data[VERSION_AT] !== 1
  )
    return false;

  const age = data.readUInt32LE(MAXIMUM_AGE_AT);
  return (
    age >= 120 &&
    age <= 30 * 24 * 60 * 60 &&
    data.length === BUNKER_V1_LEN + data.readUInt32LE(COUNT_AT) * ENTRY_LEN
  );
}

function shortVec(length) {
  const bytes = [];
  for (let rest = length; ; rest >>= 7) {
    if (rest < 0x80) return Buffer.from([...bytes, rest]);
    bytes.push((rest & 0x7f) | 0x80);
  }
}

/// A legacy message of one `migrate_bunker` for each of `migrations`, which `payer` pays. Its keys
/// are the payer, the writable bunkers and lookups, then the vaults and the system program.
function message(payer, migrations, blockhash) {
  const writable = migrations.flatMap((each) => [each.bunker, each.lookup]);
  const readonly = [...migrations.map((each) => each.vault), SYSTEM_PROGRAM, BUNKER_PROGRAM];
  const keys = [payer, ...writable, ...readonly];
  const index = (address) => keys.indexOf(address);
  const instructions = migrations.map((each) => {
    const accounts = [payer, each.bunker, each.vault, each.lookup, SYSTEM_PROGRAM].map(index);
    const data = Buffer.concat([MIGRATE_BUNKER, each.owner]);

    return Buffer.concat([
      Buffer.from([index(BUNKER_PROGRAM)]),
      shortVec(accounts.length),
      Buffer.from(accounts),
      shortVec(data.length),
      data,
    ]);
  });

  return Buffer.concat([
    Buffer.from([1, 0, readonly.length]),
    shortVec(keys.length),
    ...keys.map(fromBase58),
    fromBase58(blockhash),
    shortVec(instructions.length),
    ...instructions,
  ]);
}

async function send(signer, migrations) {
  const { value } = await rpc("getLatestBlockhash", [{ commitment: "confirmed" }]);
  const unsigned = message(signer.address, migrations, value.blockhash);
  const signature = sign(null, unsigned, signer.key);
  const transaction = Buffer.concat([shortVec(1), signature, unsigned]);
  const sent = await rpc("sendTransaction", [
    transaction.toString("base64"),
    { encoding: "base64", preflightCommitment: "confirmed" },
  ]);

  for (let attempt = 0; attempt < 60; attempt += 1) {
    const [status] = (await rpc("getSignatureStatuses", [[sent]])).value;
    if (status?.err) throw new Error(`${sent} failed: ${JSON.stringify(status.err)}`);
    if (status?.confirmationStatus === "confirmed" || status?.confirmationStatus === "finalized")
      return sent;
    await new Promise((resolve) => setTimeout(resolve, 1000));
  }

  throw new Error(`${sent} did not confirm within a minute`);
}

/// The payer's key from a Solana CLI keypair file: the 32-byte seed, then the public key.
function payer(path) {
  const bytes = Buffer.from(JSON.parse(readFileSync(path, "utf8")));
  const pkcs8 = Buffer.concat([
    Buffer.from("302e020100300506032b657004220420", "hex"),
    bytes.subarray(0, 32),
  ]);

  return {
    address: base58(bytes.subarray(32, 64)),
    key: createPrivateKey({ key: pkcs8, format: "der", type: "pkcs8" }),
  };
}

try {
  const lookups = new Map(
    (await accountsWith(WALLET_LOOKUP)).map((lookup) => [lookup.address, lookup])
  );
  const migrations = (await accountsWith(BUNKER_V2)).map((bunker) => migration(bunker, lookups));
  const current = await accountsWith(BUNKER_V1);
  console.log(
    `${migrations.length} BunkerV2, ${current.length} BunkerV1, ${lookups.size} wallet lookups`
  );
  for (const each of migrations) {
    const age = each.age === undefined ? "no lookup, 300 s" : `lookup age ${each.age || 300} s`;
    console.log(`  ${each.bunker} owner ${base58(each.owner)} vault ${each.vault} ${age}`);
  }

  if (args["dry-run"]) process.exit(0);

  const signer = payer(args.keypair);
  for (let start = 0; start < migrations.length; start += batch) {
    const sent = await send(signer, migrations.slice(start, start + batch));
    console.log(
      `migrated ${Math.min(start + batch, migrations.length)} of ${migrations.length}: ${sent}`
    );
  }

  const left = await accountsWith(BUNKER_V2);
  const migrated = await Promise.all(
    migrations.map(async (each) => {
      const { value } = await rpc("getAccountInfo", [
        each.bunker,
        { encoding: "base64", commitment: "confirmed" },
      ]);
      return value && isBunkerV1(Buffer.from(value.data[0], "base64"));
    })
  );
  const invalid = (await accountsWith(BUNKER_V1)).filter((bunker) => !isBunkerV1(bunker.data));

  if (left.length > 0 || migrated.includes(false) || invalid.length > 0)
    throw new Error(
      `${left.length} BunkerV2 remain, ${migrated.filter((ok) => !ok).length} did not migrate, ${invalid.length} BunkerV1 do not parse`
    );

  console.log(`every bunker is a BunkerV1: ${migrations.length} migrated`);
} catch (error) {
  console.error(redact(error.stack ?? `${error}`));
  process.exit(1);
}
