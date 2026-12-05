// The vault's collectibles that are no tokens, such as Core assets. The registry's
// `collectible.metadata` read names each one. Such an asset has no address that the page can derive,
// so the page reads the accounts that it created for the vault. One that someone else sends the
// vault does not show.

import { z } from "zod";

import type { Collectible } from "@/data";
import { keepValue, keptValue } from "@/devnet/kept";
import { applyingImplementation, offeredRead, runRead } from "@/devnet/reads";
import { sourceName } from "@/devnet/token-names";
import type { Offered } from "@/model/offered";

/// An asset can change hands, so the page reads it again after ten minutes. An account that no
/// implementation reads, such as a new mint, never becomes an asset, so that answer is kept for a year.
const ASSET_TTL_MS = 10 * 60 * 1000;
const NOT_AN_ASSET_TTL_MS = 365 * 24 * 60 * 60 * 1000;

const Asset = z.object({
  owner: z.string(),
  name: z.string(),
  uri: z.string(),
  source: z.string(),
});
type Asset = z.infer<typeof Asset>;
/// `asset` is `null` for an account that no implementation reads.
const Answer = z.object({ asset: Asset.nullable() });

const keyOf = (address: string) => `collectible:${address}`;

async function readAsset(offered: Offered, address: string, payer: string): Promise<Asset | null> {
  const kept = keptValue(keyOf(address), Answer);
  if (kept !== null) return kept.asset;

  const read = offeredRead(offered, "collectible.metadata");
  if (read === null) return null;

  const inputs = { asset: address };
  const implementation = await applyingImplementation(read, inputs, payer);
  if (implementation === null) {
    keepValue(keyOf(address), { asset: null }, NOT_AN_ASSET_TTL_MS);
    return null;
  }

  const outputs = await runRead(read, implementation, inputs);
  const asset = Asset.parse({ ...outputs, source: implementation });
  keepValue(keyOf(address), { asset }, ASSET_TTL_MS);

  return asset;
}

/// The assets among `created` that `owner` holds. A read that fails leaves its asset out until the
/// next load.
export async function readCollectibles(
  offered: Offered,
  owner: string,
  created: string[]
): Promise<Collectible[]> {
  const assets = await Promise.all(
    created.map(async (address) => ({
      address,
      asset: await readAsset(offered, address, owner).catch(() => null),
    }))
  );

  return assets.flatMap(({ address, asset }) =>
    asset !== null && asset.owner === owner
      ? [
          {
            name: asset.name,
            asset: address,
            uri: asset.uri || undefined,
            source: sourceName(asset.source, "collectible.metadata"),
          },
        ]
      : []
  );
}
