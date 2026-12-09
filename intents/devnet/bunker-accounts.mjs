// The bunker accounts that the devnet migration scripts read: the old bunker layout before
// create-key addresses, the bunker program's upgrade authority, and the `bunker` registry
// organization. `programs/bunker/src/legacy.rs` holds the same old layout.

import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC client.
import { base58, fromBase58 } from "../e2e/surfnet.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the PDA helper.
import { findProgramAddress } from "../programs/tools/anchor-idl.mjs";

// biome-ignore lint/security/noSecrets: The value is the bunker program's public address.
export const BUNKER_PROGRAM = "BunkZidGvKuTyPBG1CuTURiA22ExLEb8y54HnK9zpnB3";
// biome-ignore lint/security/noSecrets: The value is the registry program's public address.
export const REGISTRY_PROGRAM = "RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky";
// biome-ignore lint/security/noSecrets: The value is the upgradeable loader's public address.
const UPGRADEABLE_LOADER = "BPFLoaderUpgradeab1e11111111111111111111111";
export const BUNKER_ORGANIZATION = "bunker";

const sha256 = (bytes) => createHash("sha256").update(bytes).digest();
export const discriminator = (name) => sha256(name).subarray(0, 8);
export const BUNKER_V1 = discriminator("account:BunkerV1");
export const WALLET_LOOKUP = discriminator("account:WalletLookupV1");
const ORGANIZATION = discriminator("account:OrganizationV1");

/// The old layout: the header after the discriminator, then a `u32` count and 128-byte entries.
const OLD_HEADER_LEN = 400;
const OLD_ENTRIES_AT = 8 + OLD_HEADER_LEN + 4;
const OLD = { version: 8 + 32, kind: 8 + 33, bump: 8 + 322, mode: 8 + 324, age: 8 + 325 };
const MIGRATED_TO_AT = 8 + 329;
const SWEPT_AT = 8 + 361;
/// The layout at create-key addresses: a 431-byte header with the create key at 328.
const HEADER_LEN = 431;
const ENTRIES_AT = 8 + HEADER_LEN + 4;
const CURRENT = { kind: 8 + 33, mode: 8 + 323, age: 8 + 324, createKey: 8 + 328, reserved: 8 + 360 };
const LONGEST_AGE = 30 * 24 * 60 * 60;
const ENTRY_LEN = 128;
const ENTRY_NAME_AT = 34;

export const OWNER_KINDS = ["Ed25519", "ML-DSA-44"];
export const SCOPE_MODES = ["open", "scoped", "narrow only", "frozen"];

/// The admin intents of the `bunker` organization (`crates/bunker-text/src/scope/admin.rs`): each
/// interface, and the implementations that a wallet offers as `impl:` rules.
export const ADMIN_INTENTS = [
  { intent: "widen_scope", interface: "scope.widen", implementations: ["bunker.scope.widen"] },
  { intent: "narrow_scope", interface: "scope.narrow", implementations: ["bunker.scope.narrow"] },
  {
    intent: "set_owner",
    interface: "owner.set",
    implementations: ["bunker.owner.set.ed25519", "bunker.owner.set.mlDsa44"],
  },
  {
    intent: "configure",
    interface: "settings.configure",
    implementations: ["bunker.settings.configure"],
  },
  { intent: "add_vault", interface: "vault.add", implementations: ["bunker.vault.add"] },
];

/// The admin intents that each old mode allowed, as `LegacyScopeMode::migrated` maps them. No old
/// mode limited the owner, the message age or the vaults.
const ALLOWED_BY_MODE = {
  open: ["widen_scope", "narrow_scope", "set_owner", "configure", "add_vault"],
  scoped: ["widen_scope", "narrow_scope", "set_owner", "configure", "add_vault"],
  "narrow only": ["narrow_scope", "set_owner", "configure", "add_vault"],
  frozen: ["set_owner", "configure", "add_vault"],
};

const bunkerProgram = fromBase58(BUNKER_PROGRAM);
export const bunkerAddress = (seeds) => base58(findProgramAddress(seeds, bunkerProgram));

export function oldVault(owner) {
  return bunkerAddress([Buffer.from("vault"), owner]);
}

export function walletLookup(vault) {
  return bunkerAddress([Buffer.from("wallet"), fromBase58(vault)]);
}

export function ownerKeyAddress(kind, owner) {
  return bunkerAddress([Buffer.from("owner-key"), Buffer.from([kind]), owner]);
}

function entryNames(data, count) {
  return Array.from({ length: count }, (_, index) => {
    const at = OLD_ENTRIES_AT + index * ENTRY_LEN;
    const length = data[at + ENTRY_NAME_AT - 1];
    return data.subarray(at + ENTRY_NAME_AT, at + ENTRY_NAME_AT + length).toString("utf8");
  });
}

/// The old bunker that `data` holds at `address`, or `undefined` when it is not one. An old bunker
/// has the length of its entries after a 400-byte header, and sits at `PDA["bunker", owner]`.
export function oldBunker(address, data) {
  if (data.length < OLD_ENTRIES_AT || !data.subarray(0, 8).equals(BUNKER_V1)) return undefined;

  const count = data.readUInt32LE(OLD_ENTRIES_AT - 4);
  const owner = data.subarray(8, 40);
  if (data.length !== OLD_ENTRIES_AT + count * ENTRY_LEN || data[OLD.version] !== 1)
    return undefined;
  if (bunkerAddress([Buffer.from("bunker"), owner]) !== address) return undefined;

  const migratedTo = data.subarray(MIGRATED_TO_AT, MIGRATED_TO_AT + 32);
  const migrated = !migratedTo.every((byte) => byte === 0);
  return {
    address,
    owner,
    kind: data[OLD.kind],
    mode: SCOPE_MODES[data[OLD.mode]] ?? `unknown mode ${data[OLD.mode]}`,
    age: data.readUInt32LE(OLD.age),
    entries: entryNames(data, count),
    migratedTo: migrated ? base58(migratedTo) : undefined,
    swept: data[SWEPT_AT] === 1,
  };
}

/// Whether `data` at `address` is a bunker in the layout at create-key addresses: a known kind and
/// mode, an age in its bounds, zero reserved bytes, the length of its entries, and the address of
/// its create key.
export function isCurrentBunker(address, data) {
  if (data.length < ENTRIES_AT || !data.subarray(0, 8).equals(BUNKER_V1)) return false;

  const age = data.readUInt32LE(CURRENT.age);
  const createKey = data.subarray(CURRENT.createKey, CURRENT.createKey + 32);
  return (
    data[8 + 32] === 1 &&
    data[CURRENT.kind] <= 1 &&
    data[CURRENT.mode] <= 1 &&
    age >= 120 &&
    age <= LONGEST_AGE &&
    data.subarray(CURRENT.reserved, 8 + HEADER_LEN).every((byte) => byte === 0) &&
    data.length === ENTRIES_AT + data.readUInt32LE(ENTRIES_AT - 4) * ENTRY_LEN &&
    bunkerAddress([Buffer.from("bunker"), createKey]) === address
  );
}

/// Whether the scope rule `name` permits the admin intent `intent`.
function permits(name, intent) {
  const [kind, rest = ""] = name.split(/:(.*)/s);
  const [id] = rest.split("@");
  const qualified = (name) => `${BUNKER_ORGANIZATION}/${name}`;
  if (kind === "org") return rest === BUNKER_ORGANIZATION;
  if (kind === "interface") return id === qualified(intent.interface);
  if (kind === "impl") return intent.implementations.map(qualified).includes(id);

  return false;
}

/// The admin intents that an old bunker's entries permit and its old mode did not allow. The
/// migration keeps the entries, so the new bunker would permit them.
export function widenedAdminIntents(bunker) {
  const allowed = ALLOWED_BY_MODE[bunker.mode] ?? [];
  return ADMIN_INTENTS.filter(
    (intent) =>
      !allowed.includes(intent.intent) && bunker.entries.some((name) => permits(name, intent))
  ).map((intent) => intent.intent);
}

/// The program's accounts whose data starts with `prefix`.
export async function accountsWith(rpc, program, prefix) {
  const filter = { memcmp: { offset: 0, bytes: base58(prefix) } };
  const found = await rpc("getProgramAccounts", [
    program,
    { encoding: "base64", filters: [filter] },
  ]);

  return found.map(({ pubkey, account }) => ({
    address: pubkey,
    lamports: account.lamports,
    data: Buffer.from(account.data[0], "base64"),
  }));
}

async function accountData(rpc, address) {
  const { value } = await rpc("getAccountInfo", [
    address,
    { encoding: "base64", commitment: "confirmed" },
  ]);
  return value && { owner: value.owner, data: Buffer.from(value.data[0], "base64") };
}

/// The upgrade authority of the bunker program, from its program data account. A program data
/// account holds a `u32` tag, the slot, then an optional authority.
export async function upgradeAuthority(rpc) {
  const program = await accountData(rpc, BUNKER_PROGRAM);
  if (program?.owner !== UPGRADEABLE_LOADER)
    throw new Error("the bunker program is not upgradeable");

  const programData = await accountData(rpc, base58(program.data.subarray(4, 36)));
  if (programData === null || programData.data[12] !== 1)
    throw new Error("the bunker program has no upgrade authority");

  return base58(programData.data.subarray(13, 45));
}

/// The `bunker` organization's authority that `file` pins. The default file is the one that
/// `devnet/definitions.mjs` copies into the devnet tree.
export function pinnedAuthority(file = new URL("organizations/bunker.json", import.meta.url)) {
  return JSON.parse(readFileSync(file, "utf8")).authority;
}

/// A finding when `pinned` is not the bunker program's upgrade authority, else `undefined`.
export async function pinFinding(rpc, pinned) {
  const upgrade = await upgradeAuthority(rpc);
  if (pinned === upgrade) return undefined;

  return `the devnet tree pins ${pinned ?? "no authority"} for ${BUNKER_ORGANIZATION}, not the bunker program's upgrade authority ${upgrade}. Change devnet/organizations/${BUNKER_ORGANIZATION}.json.`;
}

export function organizationAddress(name) {
  const seeds = [Buffer.from("org"), sha256(name)];
  return base58(findProgramAddress(seeds, fromBase58(REGISTRY_PROGRAM)));
}

/// The authority of the registry organization `name`, or `undefined` when the registry holds none.
export async function organizationAuthority(rpc, name) {
  const account = await accountData(rpc, organizationAddress(name));
  if (account === null) return undefined;
  if (account.owner !== REGISTRY_PROGRAM || !account.data.subarray(0, 8).equals(ORGANIZATION))
    throw new Error(`${organizationAddress(name)} is not a registry organization`);

  return base58(account.data.subarray(8, 40));
}

/// A finding when the `bunker` organization is missing or has another authority than the bunker
/// program's upgrade authority, else `undefined`.
export async function organizationFinding(rpc) {
  const [upgrade, organization] = await Promise.all([
    upgradeAuthority(rpc),
    organizationAuthority(rpc, BUNKER_ORGANIZATION),
  ]);
  if (organization === undefined)
    return `the registry holds no organization ${BUNKER_ORGANIZATION}`;
  if (organization !== upgrade)
    return `the authority of ${BUNKER_ORGANIZATION} is ${organization}, not the bunker program's upgrade authority ${upgrade}`;

  return undefined;
}
