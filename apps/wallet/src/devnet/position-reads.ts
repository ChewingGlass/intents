// The vault's valued positions. The organization's list names the places, such as vaults and stake
// pools, by the label kind of a position read's place input. A place's read names its token, and a
// held token of a place is a position. A place's token never changes, so this browser keeps it.

import type { InterfaceDefinition, LabelEntry } from "@sdp/intents-client/service";
import { z } from "zod";
import { short } from "@/addresses";
import type { TokenBalance } from "@/devnet/holdings";
import {
  applyingImplementation,
  decimalAmount,
  type OfferedRead,
  offeredRead,
  runRead,
  text,
} from "@/devnet/reads";
import type { Offered } from "@/model/offered";
import type { ValuedPosition } from "@/positions";
import { tokenOfMint } from "@/tokens";

type PositionCard = "earn" | "liquid";

interface PositionRead {
  card: PositionCard;
  /// The outputs that name the place's token, its value, and the mint of the value.
  outputs: { shareMint: string; value: string; asset: string };
  /// A liquid staking token is spendable, so it shows in the holdings too.
  showsInHoldings: boolean;
}

/// By the read interface's name. Its input with a label kind takes the place, an `address` input
/// takes the holder, and a `u64` input takes the held amount.
const POSITION_READS: Record<string, PositionRead> = {
  "vault.position": {
    card: "earn",
    outputs: { shareMint: "shareMint", value: "assets", asset: "asset" },
    showsInHoldings: false,
  },
  "stake.liquid.value": {
    card: "liquid",
    outputs: { shareMint: "liquidMint", value: "lamports", asset: "sol" },
    showsInHoldings: true,
  },
};

export interface Place {
  read: OfferedRead;
  positionRead: PositionRead;
  entry: LabelEntry;
  implementation: string;
  shareMint: string;
}

export interface Positions {
  earn: ValuedPosition[];
  liquid: ValuedPosition[];
  /// The tokens that show as positions and not as holdings.
  hidden: ReadonlySet<string>;
}

function inputsOf(definition: InterfaceDefinition, place: string, holder: string, amount: bigint) {
  const entries = definition.inputs.map((input): [string, string] => [
    input.name,
    input.labelKind !== undefined ? place : input.type === "address" ? holder : amount.toString(),
  ]);

  return Object.fromEntries(entries);
}

const Kept = z.object({ implementation: z.string(), shareMint: z.string() });

const keyOf = (read: OfferedRead, place: string) =>
  `place:${read.definition.id}@${read.definition.version}:${place}`;

function keptPlace(key: string): z.infer<typeof Kept> | null {
  try {
    const parsed = Kept.safeParse(JSON.parse(localStorage.getItem(key) ?? "null"));
    return parsed.success ? parsed.data : null;
  } catch {
    return null;
  }
}

function keep(key: string, value: z.infer<typeof Kept> | null): void {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // The page reads the place again after a reload.
  }
}

/// The token of `entry`, by a read of a holder of nothing, or as this browser kept it. An entry that
/// no implementation of the read serves is no place.
async function placeOf(
  read: OfferedRead,
  positionRead: PositionRead,
  entry: LabelEntry,
  holder: string
): Promise<Place | null> {
  const key = keyOf(read, entry.address);
  const kept = keptPlace(key);
  if (kept !== null) return { read, positionRead, entry, ...kept };

  const inputs = inputsOf(read.definition, entry.address, holder, 0n);
  const implementation = await applyingImplementation(read, inputs, holder);
  if (implementation === null) return null;

  const shareMint = text(
    await runRead(read, implementation, inputs),
    positionRead.outputs.shareMint
  );
  keep(key, { implementation, shareMint });

  return { read, positionRead, entry, implementation, shareMint };
}

/// Every place that the chosen organizations' lists name for an offered position read.
export function placesOf(offered: Offered, holder: string): Promise<Place[]> {
  const places = Object.entries(POSITION_READS).flatMap(([name, positionRead]) => {
    const read = offeredRead(offered, name);
    const placeKind = read?.definition.inputs.find(
      (input) => input.labelKind !== undefined
    )?.labelKind;
    const list = read?.definition.suggestions;
    if (read === null || placeKind === undefined || list === undefined) return [];

    const entries = (offered.lists.get(list) ?? []).filter((entry) => entry.kind === placeKind);
    return entries.map((entry) => placeOf(read, positionRead, entry, holder));
  });

  return Promise.all(places).then((found) => found.filter((place) => place !== null));
}

async function valued(place: Place, holder: string, held: TokenBalance): Promise<ValuedPosition> {
  const { read, positionRead, entry, implementation, shareMint } = place;
  const inputs = inputsOf(read.definition, entry.address, holder, held.units);
  const outputs = await runRead(read, implementation, inputs).catch((error: unknown) => {
    keep(keyOf(read, entry.address), null);
    throw error;
  });
  const asset = text(outputs, positionRead.outputs.asset);

  return {
    place: entry.address,
    label: entry.label,
    shareMint,
    value: decimalAmount(outputs, positionRead.outputs.value),
    asset,
    symbol: tokenOfMint(asset)?.symbol ?? short(asset),
  };
}

/// The holder's positions: one read for each place whose token it holds.
export async function valuePositions(
  known: Place[],
  holder: string,
  balances: TokenBalance[]
): Promise<Positions> {
  const held = known.flatMap((place) => {
    const balance = balances.find((entry) => entry.mint === place.shareMint && entry.units > 0n);
    return balance === undefined ? [] : [{ place, balance }];
  });
  const positions = await Promise.all(
    held.map(async ({ place, balance }) => ({
      card: place.positionRead.card,
      position: await valued(place, holder, balance),
    }))
  );
  const hidden = known
    .filter((place) => !place.positionRead.showsInHoldings)
    .map((place) => place.shareMint);

  return {
    earn: positions.filter((entry) => entry.card === "earn").map((entry) => entry.position),
    liquid: positions.filter((entry) => entry.card === "liquid").map((entry) => entry.position),
    hidden: new Set(hidden),
  };
}
