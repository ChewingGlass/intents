// The vault's collectibles. A Metaplex Core asset account starts with its key byte, its owner, and
// its update authority, then its name. A Token Metadata NFT is a token whose mint has a master
// edition, which `mintFacts` in holdings.ts reads with the mint's metadata.

import { base58, fromBase64 } from "@sdp/intents-client/encoding";

import type { Collectible } from "@/data";
import type { RawAccount } from "@/devnet/rpc";
import { TOKEN_METADATA_PROGRAM } from "@/tokens";

// biome-ignore lint/security/noSecrets: a public program id.
const CORE_PROGRAM = "CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d";
/// `Key::AssetV1`, the first byte of an asset account.
const ASSET_V1 = 1;
const OWNER_OFFSET = 1;
const AUTHORITY_OFFSET = 33;
/// An update authority that names an address or a collection holds 32 more bytes.
const AUTHORITY_WITH_ADDRESS = new Set([1, 2]);
/// `Key::MasterEditionV1` and `Key::MasterEditionV2`, the first byte of a master edition account.
const MASTER_EDITION_KEYS = new Set([2, 6]);

function nameOf(data: Uint8Array): string {
  const nameAt =
    AUTHORITY_OFFSET + 1 + (AUTHORITY_WITH_ADDRESS.has(data[AUTHORITY_OFFSET] ?? 0) ? 32 : 0);
  const length = new DataView(data.buffer, data.byteOffset + nameAt, 4).getUint32(0, true);

  return new TextDecoder().decode(data.subarray(nameAt + 4, nameAt + 4 + length));
}

/// The Core asset in `account` that the vault owns, or `null`.
export function collectibleAt(
  address: string,
  account: RawAccount | null,
  vault: string
): Collectible | null {
  if (account === null || account.owner !== CORE_PROGRAM) return null;

  const data = fromBase64(account.data[0]);
  const owner = data.subarray(OWNER_OFFSET, OWNER_OFFSET + 32);
  if (data[0] !== ASSET_V1 || owner.length !== 32 || base58(owner) !== vault) return null;

  return { name: nameOf(data), asset: address, standard: "metaplexCore" };
}

export function isMasterEdition(account: RawAccount | null | undefined): boolean {
  if (account === null || account === undefined || account.owner !== TOKEN_METADATA_PROGRAM)
    return false;

  return MASTER_EDITION_KEYS.has(fromBase64(account.data[0])[0] ?? 0);
}
