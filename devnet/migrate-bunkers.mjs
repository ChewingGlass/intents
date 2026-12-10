// Moves every old bunker on devnet to a bunker at a create-key address, with the bunker program's
// temporary `migrate_bunker`, `migrate_vault_tokens` and `close_migrated_bunker`:
//
//     node devnet/migrate-bunkers.mjs --dry-run [--doppler]
//     node devnet/migrate-bunkers.mjs --keypair <payer> [--doppler]
//
// The script first lists each old bunker and what its vault holds (`bunker-inventory.mjs`), and
// what the migration leaves with the old vault. `--dry-run` stops there and sends nothing.
//
// Otherwise the payer pays every new account. For each old bunker, the script migrates it with a
// new create key, which it then discards, and sweeps each token account that can move. It closes
// the old bunker only when the old vault holds no token account, because the close strands
// whatever stays. Each step reads the old header's step first, so the script can run again after a
// failure. It ends with the inventory again, and fails while an old bunker remains.
//
// The RPC comes from `scripts/rpc.mjs`.

import { parseArgs } from "node:util";

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC client.
import { base58, fromBase58, rpcClient, TOKEN_PROGRAM } from "../e2e/surfnet.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the PDA helper.
import { findProgramAddress } from "../programs/tools/anchor-idl.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { redactor, resolveRpc } from "../scripts/rpc.mjs";
import {
  BUNKER_PROGRAM,
  bunkerAddress,
  discriminator,
  OWNER_KINDS,
  walletLookup,
  ownerKeyAddress,
  REGISTRY_PROGRAM,
} from "./bunker-accounts.mjs";
import { movable, readInventory, TOKEN_2022 } from "./bunker-inventory.mjs";
import { computeUnitLimit, keypairFile, meta, newSigner, send } from "./transactions.mjs";

const { values: args } = parseArgs({
  options: {
    doppler: { type: "boolean" },
    "dry-run": { type: "boolean" },
    keypair: { type: "string" },
  },
});

const SYSTEM_PROGRAM = "11111111111111111111111111111111";
// biome-ignore lint/security/noSecrets: The value is the associated token program's public address.
const ASSOCIATED_TOKEN = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
// biome-ignore lint/security/noSecrets: The value is the slot hashes sysvar's public address.
const SLOT_HASHES = "SysvarS1otHashes111111111111111111111111111";
/// The SHA-256 of the empty name, which names a vault's own book.
const OWN_BOOK_NAME_HASH = Buffer.from(
  "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
  "hex"
);
/// A sweep's fixed accounts and three for each token account fit a legacy transaction.
const SWEEPS_PER_TRANSACTION = 4;
/// `migrate_bunker` of a scoped bunker measured about 55,000 units in the program tests.
const COMPUTE_UNITS = 200_000;
const LAMPORTS_PER_SOL = 1_000_000_000;

if (!args["dry-run"] && !args.keypair)
  throw new Error("--keypair <payer> is required without --dry-run");

const url = await resolveRpc("devnet");
const redact = redactor(url);
const rpc = rpcClient(url);

const vaultOf = (bunker) => bunkerAddress([Buffer.from("vault"), fromBase58(bunker), Buffer.from([0])]);
const associated = (owner, mint, program) =>
  base58(
    findProgramAddress(
      [fromBase58(owner), fromBase58(program), fromBase58(mint)],
      fromBase58(ASSOCIATED_TOKEN)
    )
  );

function migrateBunker(payer, createKey, entry) {
  const bunker = bunkerAddress([Buffer.from("bunker"), fromBase58(createKey)]);
  const vault = vaultOf(bunker);
  const book = findProgramAddress(
    [Buffer.from("labels"), fromBase58(vault), OWN_BOOK_NAME_HASH],
    fromBase58(REGISTRY_PROGRAM)
  );
  const accounts = [
    meta(payer, { signer: true, writable: true }),
    meta(createKey, { signer: true }),
    meta(bunker, { writable: true }),
    meta(SYSTEM_PROGRAM),
    meta(SLOT_HASHES),
    meta(vault),
    meta(base58(book), { writable: true }),
    meta(REGISTRY_PROGRAM),
    meta(ownerKeyAddress(entry.kind, entry.owner), { writable: true }),
    meta(walletLookup(vault), { writable: true }),
    meta(entry.address, { writable: true }),
  ];
  const data = Buffer.concat([
    discriminator("global:migrate_bunker"),
    entry.owner,
    Buffer.from([entry.kind]),
  ]);

  return { program: BUNKER_PROGRAM, accounts, data };
}

function sweep(payer, entry, bunker, program, tokens) {
  const vault = vaultOf(bunker);
  const fixed = [
    meta(payer, { signer: true, writable: true }),
    meta(entry.address, { writable: true }),
    meta(entry.vault),
    meta(bunker),
    meta(vault, { writable: true }),
    meta(program),
    meta(ASSOCIATED_TOKEN),
    meta(SYSTEM_PROGRAM),
  ];
  const triples = tokens.flatMap((token) => [
    meta(token.mint),
    meta(token.address, { writable: true }),
    meta(associated(vault, token.mint, program), { writable: true }),
  ]);
  const data = Buffer.concat([discriminator("global:migrate_vault_tokens"), entry.owner]);

  return { program: BUNKER_PROGRAM, accounts: [...fixed, ...triples], data };
}

function closeBunker(entry, bunker) {
  const accounts = [
    meta(entry.address, { writable: true }),
    meta(entry.vault, { writable: true }),
    meta(walletLookup(entry.vault), { writable: true }),
    meta(bunker),
    meta(vaultOf(bunker), { writable: true }),
    meta(SYSTEM_PROGRAM),
  ];
  const data = Buffer.concat([discriminator("global:close_migrated_bunker"), entry.owner]);

  return { program: BUNKER_PROGRAM, accounts, data };
}

/// The token accounts that the old vault holds now.
async function heldTokenAccounts(vault) {
  const lists = await Promise.all(
    [TOKEN_PROGRAM, TOKEN_2022].map((programId) =>
      rpc("getTokenAccountsByOwner", [vault, { programId }, { encoding: "base64" }])
    )
  );

  return lists.flatMap(({ value }) => value.map(({ pubkey }) => pubkey));
}

/// Each sweep transaction of the entry's token accounts that can move. A vault without one still
/// sends one empty sweep, which records the step that the close needs.
function sweeps(payer, entry, bunker) {
  const batches = [TOKEN_PROGRAM, TOKEN_2022].flatMap((program) => {
    const tokens = entry.tokens.filter((token) => token.programId === program && movable(token));
    const batches = Math.ceil(tokens.length / SWEEPS_PER_TRANSACTION);
    return Array.from({ length: batches }, (_, at) => {
      const batch = tokens.slice(at * SWEEPS_PER_TRANSACTION, (at + 1) * SWEEPS_PER_TRANSACTION);
      return sweep(payer, entry, bunker, program, batch);
    });
  });

  return batches.length > 0 || entry.swept ? batches : [sweep(payer, entry, bunker, TOKEN_PROGRAM, [])];
}

async function migrate(payer, entry) {
  let bunker = entry.migratedTo;
  if (bunker === undefined) {
    const createKey = newSigner();
    const instruction = migrateBunker(payer.address, createKey.address, entry);
    const sent = await send(rpc, [payer, createKey], [computeUnitLimit(COMPUTE_UNITS), instruction]);
    bunker = bunkerAddress([Buffer.from("bunker"), fromBase58(createKey.address)]);
    console.log(`  ${entry.address} migrated to ${bunker}: ${sent}`);
  }

  for (const instruction of sweeps(payer.address, entry, bunker)) {
    const sent = await send(rpc, [payer], [computeUnitLimit(COMPUTE_UNITS), instruction]);
    console.log(`  ${entry.address} swept ${(instruction.accounts.length - 8) / 3} token accounts: ${sent}`);
  }

  const held = await heldTokenAccounts(entry.vault);
  if (held.length > 0) {
    console.log(`  ${entry.address} not closed: its old vault holds ${held.join(", ")}`);
    return;
  }

  const sent = await send(rpc, [payer], [closeBunker(entry, bunker)]);
  console.log(`  ${entry.address} closed: ${sent}`);
}

function print(entry) {
  const sol = (lamports) => `${lamports / LAMPORTS_PER_SOL} SOL`;
  const step = entry.migratedTo ? ` migrated to ${entry.migratedTo}${entry.swept ? ", swept" : ""}` : "";
  console.log(
    `  ${entry.address} ${OWNER_KINDS[entry.kind] ?? `kind ${entry.kind}`} owner ${base58(entry.owner)}${step}`
  );
  console.log(
    `    scope ${entry.mode}, ${entry.entries.length} entries, age ${entry.age} s, lookup ${entry.lookup ?? "none"}, key account ${entry.ownerKey ?? "none"}`
  );
  for (const name of entry.entries) console.log(`      entry ${name}`);
  console.log(`    vault ${entry.vault} ${sol(entry.lamports)}`);
  for (const token of entry.tokens) {
    const program = token.programId === TOKEN_2022 ? "Token-2022" : "SPL";
    const blockers = movable(token) ? "moves" : `cannot move: ${token.blockers.join(", ")}`;
    console.log(
      `      ${program} ${token.address} mint ${token.mint} ${token.tokenAmount.uiAmountString}, ${blockers}`
    );
  }
}

/// What the migration leaves with each old vault: token accounts that cannot move, stake accounts,
/// authorities, and Squads memberships.
function stranded(entry) {
  const sol = (lamports) => `${lamports / LAMPORTS_PER_SOL} SOL`;

  return [
    ...entry.tokens
      .filter((token) => !movable(token))
      .map((token) => `token account ${token.address}: ${token.blockers.join(", ")}`),
    ...entry.stakes.map(
      (stake) => `stake ${stake.address} ${sol(stake.lamports)} as ${stake.roles.join(" and ")}`
    ),
    ...entry.authorities.map((each) => `${each.role} of ${each.address}`),
    ...entry.multisigs.map((each) => {
      const role = each.configAuthority ? "config authority" : `member ${each.permissions}`;
      const vote = each.voteNeeded ? "its vote is needed" : "its vote is not needed";
      return `squads ${each.address} ${role}, threshold ${each.threshold} of ${each.voters} voters, ${vote}`;
    }),
  ];
}

function printStranded(entries) {
  const left = entries.map((entry) => ({ entry, items: stranded(entry) }));
  const count = left.reduce((sum, { items }) => sum + items.length, 0);
  console.log(`stranded with the old vaults: ${count}`);
  for (const { entry, items } of left.filter(({ items }) => items.length > 0)) {
    console.log(`  old vault ${entry.vault} of ${entry.address}`);
    for (const item of items) console.log(`    ${item}`);
  }
}

function summary(entries) {
  const count = (test) => entries.filter(test).length;
  const tokens = entries.flatMap((entry) => entry.tokens);
  const multisigs = entries.flatMap((entry) => entry.multisigs);
  const kinds = OWNER_KINDS.map((name, kind) => `${count((entry) => entry.kind === kind)} ${name}`);
  const scoped = count((entry) => entry.entries.length > 0);
  const closed = count((entry) => entry.mode !== "open");
  const needed = multisigs.filter((each) => each.voteNeeded).length;

  console.log(
    [
      `${entries.length} old bunkers (${kinds.join(", ")}), ${count((entry) => entry.migratedTo)} migrated`,
      `${scoped} with scope entries, ${closed} not open`,
      `${tokens.length} token accounts, ${tokens.filter((token) => !movable(token)).length} that cannot move`,
      `${entries.flatMap((entry) => entry.stakes).length} stake accounts`,
      `${entries.flatMap((entry) => entry.authorities).length} authorities that the vault holds`,
      `${multisigs.length} multisig memberships, ${needed} that need the vault's vote`,
    ].join("\n")
  );
}

function report(inventory) {
  console.log(
    `${inventory.bunkerAccounts} BunkerV1 accounts, ${inventory.entries.length} in the old layout, ${inventory.multisigs} Squads multisigs read`
  );
  for (const entry of inventory.entries) print(entry);
  summary(inventory.entries);
}

try {
  const before = await readInventory(rpc);
  report(before);
  printStranded(before.entries);
  if (args["dry-run"]) process.exit(0);

  const payer = keypairFile(args.keypair);
  console.log(`migrating ${before.entries.length} old bunkers, paid by ${payer.address}`);
  for (const entry of before.entries) await migrate(payer, entry);

  console.log("after the migration:");
  const after = await readInventory(rpc);
  report(after);
  printStranded(before.entries);
  if (after.entries.length > 0) throw new Error(`${after.entries.length} old bunkers remain`);
} catch (error) {
  console.error(redact(error.stack ?? `${error}`));
  process.exit(1);
}
