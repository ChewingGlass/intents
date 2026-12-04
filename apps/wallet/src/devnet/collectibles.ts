// The vault's Metaplex Core assets. An asset account starts with its key byte, its owner, and its
// update authority, then its name.

import { base58, fromBase64 } from "@sdp/intents-client/encoding";

import type { Collectible } from "@/data";
import type { RawAccount } from "@/devnet/rpc";

// biome-ignore lint/security/noSecrets: a public program id.
const CORE_PROGRAM = "CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d";
/// `Key::AssetV1`, the first byte of an asset account.
const ASSET_V1 = 1;
const OWNER_OFFSET = 1;
const AUTHORITY_OFFSET = 33;
/// An update authority that names an address or a collection holds 32 more bytes.
const AUTHORITY_WITH_ADDRESS = new Set([1, 2]);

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

  return { name: nameOf(data), asset: address };
}
