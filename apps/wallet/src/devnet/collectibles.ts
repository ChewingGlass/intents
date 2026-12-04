// The vault's Metaplex Core assets. An asset account starts with its key byte, its owner, and its
// update authority, then its name.

import { fromBase64 } from "@sdp/intents-client/encoding";
import { z } from "zod";
import type { Collectible } from "@/data";

import { rpc } from "@/devnet/rpc";

// biome-ignore lint/security/noSecrets: a public program id.
const CORE_PROGRAM = "CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d";
/// `Key::AssetV1`, which `getProgramAccounts` takes in base58.
const ASSET_KEY = "2";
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

export async function collectiblesOf(vault: string): Promise<Collectible[]> {
  const accounts = await rpc(
    "getProgramAccounts",
    [
      CORE_PROGRAM,
      {
        encoding: "base64",
        commitment: "confirmed",
        filters: [
          { memcmp: { offset: 0, bytes: ASSET_KEY } },
          { memcmp: { offset: OWNER_OFFSET, bytes: vault } },
        ],
      },
    ],
    z.array(
      z.object({
        pubkey: z.string(),
        account: z.object({ data: z.tuple([z.string(), z.string()]) }),
      })
    )
  );

  return accounts.map(({ pubkey, account }) => ({
    name: nameOf(fromBase64(account.data[0])),
    asset: pubkey,
  }));
}
