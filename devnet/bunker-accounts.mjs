// The bunker accounts that the devnet checks read: the bunker layout, the bunker program's upgrade
// authority, and the `bunker` registry organization.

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
const ORGANIZATION = discriminator("account:OrganizationV1");

/// The bunker layout: a 431-byte header with the create key at 328 and the config authority at 360,
/// then a `u32` count and 128-byte entries.
const HEADER_LEN = 431;
const ENTRIES_AT = 8 + HEADER_LEN + 4;
const FIELD_AT = { kind: 8 + 33, mode: 8 + 323, age: 8 + 324, createKey: 8 + 328, reserved: 8 + 392 };
const LONGEST_AGE = 30 * 24 * 60 * 60;
const ENTRY_LEN = 128;

const bunkerProgram = fromBase58(BUNKER_PROGRAM);
export const bunkerAddress = (seeds) => base58(findProgramAddress(seeds, bunkerProgram));

/// Whether `data` at `address` is a bunker: a known kind and mode, an age in its bounds, zero
/// reserved bytes, the length of its entries, and the address of its create key.
export function isBunker(address, data) {
  if (data.length < ENTRIES_AT || !data.subarray(0, 8).equals(BUNKER_V1)) return false;

  const age = data.readUInt32LE(FIELD_AT.age);
  const createKey = data.subarray(FIELD_AT.createKey, FIELD_AT.createKey + 32);
  return (
    data[8 + 32] === 1 &&
    data[FIELD_AT.kind] <= 1 &&
    data[FIELD_AT.mode] <= 1 &&
    age >= 120 &&
    age <= LONGEST_AGE &&
    data.subarray(FIELD_AT.reserved, 8 + HEADER_LEN).every((byte) => byte === 0) &&
    data.length === ENTRIES_AT + data.readUInt32LE(ENTRIES_AT - 4) * ENTRY_LEN &&
    bunkerAddress([Buffer.from("bunker"), createKey]) === address
  );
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
