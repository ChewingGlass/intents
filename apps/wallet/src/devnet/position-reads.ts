// The vault's valued positions (`DESIGN.md`, 4.20). A read values a position when one output names
// the held token with the label kind `position`, and one input names the place by its label kind.
// The chosen organizations' lists name the places. A read of a place with no holding names the
// place's token, which never changes, so this browser keeps it.

import {
  amountMintOf,
  type InterfaceDefinition,
  type InterfaceOutput,
  type LabelEntry,
} from "@sdp/intents-client/service";
import type { Offered } from "@sdp/intents-command/model/offered";
import { z } from "zod";

import type { TokenBalance } from "@/devnet/holdings";
import { decimalAmount, type OfferedRead, readApplying, runRead, text } from "@/devnet/reads";
import type { TokenNames } from "@/devnet/token-names";
import type { ValuedPosition } from "@/positions";

/// The label kind of a read's output that names the held token of a position.
const POSITION_KIND = "position";

/// Where a position shows, by the label kind of its place. A liquid staking token is spendable, so
/// it also shows in the holdings. Any other kind is a position that earns.
const PLACE_KINDS: Record<string, { card: Card; spendable: boolean }> = {
  "stake.pool": { card: "liquid", spendable: true },
};
const EARNS = { card: "earn", spendable: false } as const;

type Card = "earn" | "liquid";

/// The outputs of a position read that the page uses, by name: the held token, the amount that the
/// holding is worth, and the mint of that amount.
interface PositionOutputs {
  token: string;
  value: string;
  asset: string;
}

export interface Place {
  read: OfferedRead;
  outputs: PositionOutputs;
  entry: LabelEntry;
  card: Card;
  spendable: boolean;
  implementation: string;
  shareMint: string;
}

export interface Positions {
  earn: ValuedPosition[];
  liquid: ValuedPosition[];
  /// The tokens that show as positions and not as holdings.
  hidden: ReadonlySet<string>;
}

const outputOf = (reference: string | null) => /^\{outputs\.(\w+)\}$/.exec(reference ?? "")?.[1];

/// The outputs of a position read, or `null` for a read that values no position. The value is the
/// amount output in a mint other than the held token.
function positionOutputs(definition: InterfaceDefinition): PositionOutputs | null {
  const token = definition.outputs.find((output) => output.labelKind === POSITION_KIND)?.name;
  const mintOf = (output: InterfaceOutput) => outputOf(amountMintOf(output.display?.amount));
  const value = definition.outputs.find((output) => {
    const mint = mintOf(output);
    return mint !== undefined && mint !== token;
  });
  const asset = value === undefined ? undefined : mintOf(value);

  return token === undefined || value === undefined || asset === undefined
    ? null
    : { token, value: value.name, asset };
}

/// Its input with a label kind takes the place, an `address` input takes the holder, and a `u64`
/// input takes the held amount.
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

type PlaceShape = Omit<Place, "implementation" | "shareMint">;

/// The token of a place, by a read of a holder of nothing, or as this browser kept it. An entry that
/// no implementation of the read serves is no place.
async function placeOf(shape: PlaceShape, holder: string): Promise<Place | null> {
  const { read, entry, outputs } = shape;
  const key = keyOf(read, entry.address);
  const kept = keptPlace(key);
  if (kept !== null) return { ...shape, ...kept };

  const applied = await readApplying(read, inputsOf(read.definition, entry.address, holder, 0n));
  if (applied === null) return null;

  const { implementation } = applied;
  const shareMint = text(applied.outputs, outputs.token);
  keep(key, { implementation, shareMint });

  return { ...shape, implementation, shareMint };
}

/// Every place that the chosen organizations' lists name for an offered position read.
export function placesOf(offered: Offered, holder: string): Promise<Place[]> {
  const shapes = [...offered.definitions.values()].flatMap((definition): PlaceShape[] => {
    const outputs = definition.read === true ? positionOutputs(definition) : null;
    const implementations = offered.implementations.get(definition.id) ?? [];
    const placeKind = definition.inputs.find((input) => input.labelKind !== undefined)?.labelKind;
    const list = definition.suggestions;
    if (
      outputs === null ||
      implementations.length === 0 ||
      placeKind === undefined ||
      list === undefined
    )
      return [];

    const read = { definition, implementations };
    const entries = (offered.lists.get(list) ?? []).filter((entry) => entry.kind === placeKind);
    return entries.map((entry) => ({ read, outputs, entry, ...(PLACE_KINDS[placeKind] ?? EARNS) }));
  });

  return Promise.all(shapes.map((shape) => placeOf(shape, holder))).then((found) =>
    found.filter((place) => place !== null)
  );
}

/// `names` names the asset. The page reads the names in the same batch as the values, so the read
/// starts before the names arrive.
async function valued(
  place: Place,
  holder: string,
  held: TokenBalance,
  names: Promise<TokenNames>
): Promise<ValuedPosition> {
  const { read, outputs, entry, implementation, shareMint } = place;
  const inputs = inputsOf(read.definition, entry.address, holder, held.units);
  const answer = await runRead(read, implementation, inputs).catch((error: unknown) => {
    keep(keyOf(read, entry.address), null);
    throw error;
  });
  const asset = text(answer, outputs.asset);

  return {
    place: entry.address,
    label: entry.label,
    shareMint,
    value: decimalAmount(answer, outputs.value),
    asset,
    symbol: (await names).info(asset, 0).symbol,
  };
}

/// The holder's positions: one read for each place whose token it holds.
export async function valuePositions(
  known: Place[],
  holder: string,
  balances: TokenBalance[],
  names: Promise<TokenNames>
): Promise<Positions> {
  const held = known.flatMap((place) => {
    const balance = balances.find((entry) => entry.mint === place.shareMint && entry.units > 0n);
    return balance === undefined ? [] : [{ place, balance }];
  });
  const positions = await Promise.all(
    held.map(async ({ place, balance }) => ({
      card: place.card,
      position: await valued(place, holder, balance, names),
    }))
  );
  const hidden = known.filter((place) => !place.spendable).map((place) => place.shareMint);

  return {
    earn: positions.filter((entry) => entry.card === "earn").map((entry) => entry.position),
    liquid: positions.filter((entry) => entry.card === "liquid").map((entry) => entry.position),
    hidden: new Set(hidden),
  };
}
