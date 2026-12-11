// Closes every index, version and buffer account of the registry on devnet, with the registry's
// temporary `close_document_account`. It goes with that instruction after the wipe:
//
//     node devnet/wipe-registry.mjs --dry-run [--doppler]
//     node devnet/wipe-registry.mjs --keypair <registry admin> [--doppler]
//
// A config of the layout before `pause_authority` blocks every other registry instruction. So the
// script first sends the temporary `migrate_config` for it. That moves the pause authority from the
// old `DefinitionPauseV1` account into the config, and closes the old account to the admin.
//
// The script lists the registry accounts by kind with their rent. It saves a snapshot of the
// bunker accounts, the label books, the other kept registry accounts and the vault balances to
// `target/devnet/wipe-before.json`. `--dry-run` sends nothing.
//
// Otherwise the admin signs and pays, and the rent goes to the admin. Each transaction holds as
// many closes as fit. The script lists the accounts again on each run, so a second run continues
// after a failure. At the end it saves `target/devnet/wipe-after.json`. It fails when an index, a
// version or a buffer remains, or when the two snapshots differ.
//
// The RPC comes from `scripts/rpc.mjs`.

import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { parseArgs } from "node:util";

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC client.
import { base58, fromBase58, rpcClient } from "../e2e/surfnet.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the PDA helper.
import { findProgramAddress } from "../programs/tools/anchor-idl.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { redactor, resolveRpc } from "../scripts/rpc.mjs";
import {
  BUNKER_PROGRAM,
  bunkerAddress,
  discriminator,
  isBunker,
  REGISTRY_PROGRAM,
} from "./bunker-accounts.mjs";
import { keypairFile, meta, send, transactionSize } from "./transactions.mjs";

const { values: args } = parseArgs({
  options: {
    doppler: { type: "boolean" },
    "dry-run": { type: "boolean" },
    keypair: { type: "string" },
  },
});

const CLOSED_KINDS = ["VersionIndexV1", "InterfaceV1", "ImplementationV1", "CircuitV1", "BufferV1"];
const KEPT_KINDS = ["RegistryConfigV1", "OrganizationV1", "LabelsV1", "IntentScratchV1"];
const MIGRATED_KINDS = ["DefinitionPauseV1"];
const KINDS = new Map(
  [...CLOSED_KINDS, ...KEPT_KINDS, ...MIGRATED_KINDS].map((kind) => [
    discriminator(`account:${kind}`).toString("hex"),
    kind,
  ])
);
const CONFIG_ADMIN_AT = 8;
const CONFIG_BEFORE_PAUSE_LEN = 8 + 33;
const CONFIG_PAUSE_AUTHORITY_AT = 8 + 33;
const DEFINITION_PAUSE_AUTHORITY_AT = 8;
const LABELS_OWNER_AT = 8 + 32;
const PACKET_BYTES = 1232;
const MULTIPLE_ACCOUNTS_LIMIT = 100;
const SYSTEM_PROGRAM = "11111111111111111111111111111111";
const LAMPORTS_PER_SOL = 1_000_000_000;
const SNAPSHOTS = new URL("../target/devnet/", import.meta.url);

if (!args["dry-run"] && !args.keypair)
  throw new Error("--keypair <registry admin> is required without --dry-run");

const url = await resolveRpc("devnet");
const redact = redactor(url);
const rpc = rpcClient(url);

const sol = (lamports) => `${(lamports / LAMPORTS_PER_SOL).toFixed(4)} SOL`;
const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");
const kindOf = (data) => KINDS.get(data.subarray(0, 8).toString("hex")) ?? "unknown";
const isClosed = (account) => CLOSED_KINDS.includes(account.kind);

async function programAccounts(program) {
  const found = await rpc("getProgramAccounts", [
    program,
    { encoding: "base64", commitment: "confirmed" },
  ]);

  return found.map(({ pubkey, account }) => {
    const data = Buffer.from(account.data[0], "base64");
    return { address: pubkey, lamports: account.lamports, data };
  });
}

async function registryAccounts() {
  const accounts = await programAccounts(REGISTRY_PROGRAM);

  return accounts.map((account) => ({ ...account, kind: kindOf(account.data) }));
}

/// The account at each address, or `undefined` for an address that holds no account.
async function accountsAt(addresses) {
  const chunks = Array.from(
    { length: Math.ceil(addresses.length / MULTIPLE_ACCOUNTS_LIMIT) },
    (_, at) => addresses.slice(at * MULTIPLE_ACCOUNTS_LIMIT, (at + 1) * MULTIPLE_ACCOUNTS_LIMIT)
  );
  const answers = await Promise.all(
    chunks.map((chunk) =>
      rpc("getMultipleAccounts", [chunk, { encoding: "base64", commitment: "confirmed" }])
    )
  );
  const values = answers.flatMap(({ value }) => value);

  return addresses.map((address, at) => {
    const account = values[at];
    if (!account) return undefined;
    return { address, lamports: account.lamports, data: Buffer.from(account.data[0], "base64") };
  });
}

/// The lamports of each address, or 0 for an address that holds no account.
async function balances(addresses) {
  const accounts = await accountsAt(addresses);

  return Object.fromEntries(addresses.map((address, at) => [address, accounts[at]?.lamports ?? 0]));
}

const record = (accounts, extra = () => ({})) =>
  Object.fromEntries(
    accounts.map((account) => [
      account.address,
      {
        lamports: account.lamports,
        sha256: sha256(account.data),
        data: account.data.toString("base64"),
        ...extra(account),
      },
    ])
  );

const bookOwner = (book) => base58(book.data.subarray(LABELS_OWNER_AT, LABELS_OWNER_AT + 32));
const firstVault = (bunker) =>
  bunkerAddress([Buffer.from("vault"), fromBase58(bunker.address), Buffer.from([0])]);

/// What the wipe must not change. The vaults are the owners of the label books and the first vault
/// of each bunker. `admin` pays the wipe, so its balance is left out.
async function snapshot(registry, admin) {
  const bunkers = await programAccounts(BUNKER_PROGRAM);
  const books = registry.filter((account) => account.kind === "LabelsV1");
  const kept = registry.filter((account) => !isClosed(account) && account.kind !== "LabelsV1");
  const vaults = [
    ...books.map(bookOwner),
    ...bunkers.filter((bunker) => isBunker(bunker.address, bunker.data)).map(firstVault),
  ];
  const watched = [...new Set(vaults)].filter((address) => address !== admin).sort();

  return {
    bunkerAccounts: record(bunkers),
    labelBooks: record(books, (book) => ({ owner: bookOwner(book) })),
    keptRegistryAccounts: record(kept, (account) => ({ kind: account.kind })),
    vaultBalances: await balances(watched),
  };
}

/// The accounts of `before` read again by address. `getProgramAccounts` on devnet can leave out
/// accounts, so a second listing is not a fair comparison.
async function snapshotAgain(before) {
  const reread = async (section) =>
    (await accountsAt(Object.keys(before[section]))).filter(Boolean);
  const [bunkers, books, kept] = await Promise.all(
    ["bunkerAccounts", "labelBooks", "keptRegistryAccounts"].map(reread)
  );

  return {
    bunkerAccounts: record(bunkers),
    labelBooks: record(books, (book) => ({ owner: bookOwner(book) })),
    keptRegistryAccounts: record(kept, (account) => ({ kind: kindOf(account.data) })),
    vaultBalances: await balances(Object.keys(before.vaultBalances)),
  };
}

function save(name, value) {
  mkdirSync(SNAPSHOTS, { recursive: true });
  const file = new URL(name, SNAPSHOTS);
  writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`);
  console.log(`snapshot ${file.pathname}`);
}

/// Each entry of a snapshot section that differs between `before` and `after`.
function differences(before, after) {
  return Object.keys(before).flatMap((section) => {
    const keys = new Set([...Object.keys(before[section]), ...Object.keys(after[section])]);
    return [...keys]
      .filter((key) => JSON.stringify(before[section][key]) !== JSON.stringify(after[section][key]))
      .map((key) => `${section} ${key} changed`);
  });
}

function report(registry) {
  const kinds = [...CLOSED_KINDS, ...MIGRATED_KINDS, ...KEPT_KINDS, "unknown"];
  for (const kind of kinds) {
    const accounts = registry.filter((account) => account.kind === kind);
    const rent = accounts.reduce((sum, account) => sum + account.lamports, 0);
    const action = CLOSED_KINDS.includes(kind) || MIGRATED_KINDS.includes(kind) ? "close" : "keep";
    console.log(
      `  ${kind.padEnd(18)} ${String(accounts.length).padStart(4)} ${sol(rent)} ${action}`
    );
  }
}

function configAdmin(registry) {
  const configs = registry.filter((account) => account.kind === "RegistryConfigV1");
  if (configs.length !== 1) throw new Error(`the registry holds ${configs.length} configs, not 1`);

  return base58(configs[0].data.subarray(CONFIG_ADMIN_AT, CONFIG_ADMIN_AT + 32));
}

const registryAddress = (seed) =>
  base58(findProgramAddress([Buffer.from(seed)], fromBase58(REGISTRY_PROGRAM)));
const CONFIG = registryAddress("config");
const DEFINITION_PAUSE = registryAddress("definition-pause");

function adminSigner(admin) {
  const signer = keypairFile(args.keypair);
  if (signer.address !== admin)
    throw new Error(`the keypair is ${signer.address}, not the registry admin ${admin}`);

  return signer;
}

/// The admin signs, pays the rent of the grown config, and takes the rent of the old pause account.
function migrateConfigInstruction(admin) {
  const accounts = [
    meta(CONFIG, { writable: true }),
    meta(admin, { signer: true, writable: true }),
    meta(DEFINITION_PAUSE, { writable: true }),
    meta(SYSTEM_PROGRAM),
  ];

  return { program: REGISTRY_PROGRAM, accounts, data: discriminator("global:migrate_config") };
}

/// Sends `migrate_config` when the config has the layout before `pause_authority`, and checks the
/// result. Returns whether it sent the migration.
async function migrateConfig(admin) {
  const [config, pause] = await accountsAt([CONFIG, DEFINITION_PAUSE]);
  if (config.data.length !== CONFIG_BEFORE_PAUSE_LEN) {
    console.log(`config ${CONFIG}: ${config.data.length} bytes, no migration`);
    return false;
  }

  if (pause === undefined || kindOf(pause.data) !== "DefinitionPauseV1")
    throw new Error(
      `the config needs migrate_config, but ${DEFINITION_PAUSE} holds no DefinitionPauseV1`
    );

  const pauseAuthority = pause.data.subarray(
    DEFINITION_PAUSE_AUTHORITY_AT,
    DEFINITION_PAUSE_AUTHORITY_AT + 32
  );
  console.log(
    `config ${CONFIG}: ${config.data.length} bytes. migrate_config: pause authority ${base58(pauseAuthority)}, close ${DEFINITION_PAUSE} for ${sol(pause.lamports)}`
  );
  if (args["dry-run"]) return false;

  const sent = await send(rpc, [adminSigner(admin)], [migrateConfigInstruction(admin)]);
  console.log(`  migrated: ${sent}`);

  const [migrated, closed] = await accountsAt([CONFIG, DEFINITION_PAUSE]);
  const stored = migrated?.data.subarray(CONFIG_PAUSE_AUTHORITY_AT);
  if (stored === undefined || !stored.equals(pauseAuthority) || closed !== undefined)
    throw new Error("migrate_config did not write the pause authority or close the old account");

  return true;
}

/// The admin signs, and takes the rent as the recipient.
function closeDocumentAccount(admin, account) {
  const accounts = [
    meta(CONFIG),
    meta(admin, { signer: true }),
    meta(account, { writable: true }),
    meta(admin, { writable: true }),
  ];

  return {
    program: REGISTRY_PROGRAM,
    accounts,
    data: discriminator("global:close_document_account"),
  };
}

/// The closes in transactions of at most one packet each.
function batches(admin, accounts) {
  const closes = accounts.map((account) => closeDocumentAccount(admin, account.address));

  return closes.reduce((batches, close) => {
    const last = batches.at(-1);
    if (last !== undefined && transactionSize(admin, [...last, close]) <= PACKET_BYTES)
      last.push(close);
    else batches.push([close]);

    return batches;
  }, []);
}

async function wipe(admin, transactions) {
  const payer = adminSigner(admin);

  for (const [at, instructions] of transactions.entries()) {
    const sent = await send(rpc, [payer], instructions);
    console.log(`  ${at + 1}/${transactions.length} closed ${instructions.length}: ${sent}`);
  }
}

try {
  const listed = await registryAccounts();
  const admin = configAdmin(listed);
  const registry = (await migrateConfig(admin)) ? await registryAccounts() : listed;
  console.log(`registry ${REGISTRY_PROGRAM}: ${registry.length} accounts`);
  report(registry);

  const before = await snapshot(registry, admin);
  save("wipe-before.json", before);

  const closed = registry.filter(isClosed);
  const transactions = batches(admin, closed);
  const rent = closed.reduce((sum, account) => sum + account.lamports, 0);
  console.log(
    `${closed.length} accounts to close in ${transactions.length} transactions, ${sol(rent)} to the admin ${admin}`
  );
  if (!args["dry-run"]) await wipe(admin, transactions);

  const after = await registryAccounts();
  console.log(`after: ${after.length} accounts`);
  report(after);
  const afterSnapshot = await snapshotAgain(before);
  save("wipe-after.json", afterSnapshot);

  const changed = differences(before, afterSnapshot);
  for (const line of changed) console.log(`  ${line}`);
  const left = after.filter(isClosed).length;
  if (!args["dry-run"] && left > 0)
    throw new Error(`${left} index, version or buffer accounts remain`);
  if (changed.length > 0) throw new Error(`${changed.length} kept accounts changed`);
  console.log("no kept account changed");
} catch (error) {
  console.error(redact(error.stack ?? `${error}`));
  process.exit(1);
}
