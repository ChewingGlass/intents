// The chewing.glass definitions from `intents/definitions`, and the devnet assets list, as the
// registry serves them, and a command context that offers every interface.

import type { InterfaceDefinition, LabelEntry } from "@sdp/intents-client/service";
import { z } from "zod";

import type { CommandContext, Scope } from "#/context";
import { NO_LOOKUPS } from "#/lookups";
import type { Offered, OfferedImplementation } from "#/model/offered";
import type { CommandWallet } from "#/model/wallet";
import { NO_QUOTES } from "#/quotes";
import { testWallet } from "#/test/wallet";

const INTERFACES = import.meta.glob(
  "../../../../intents/definitions/chewing.glass/interfaces/**/*.json",
  {
    eager: true,
    import: "default",
  }
);
const IMPLEMENTATIONS = import.meta.glob(
  "../../../../intents/definitions/chewing.glass/implementations/**/*.json",
  { eager: true, import: "default" }
);
const ASSETS = import.meta.glob("../../../../intents/devnet/labels/assets.json", {
  eager: true,
  import: "default",
});

const ArrayType = z.object({ array: z.string() });
const Bound = z.union([z.string(), z.number(), z.boolean(), z.array(z.string())]);
/// An interface file of `intents/definitions`, with the fields that the registry serves.
export const InterfaceFile = z.object({
  id: z.string(),
  version: z.string(),
  read: z.literal(true).exactOptional(),
  suggestions: z.string().exactOptional(),
  reads: z
    .array(
      z.object({ name: z.string(), interface: z.string(), inputs: z.record(z.string(), Bound) })
    )
    .exactOptional(),
  inputs: z.array(
    z.object({
      name: z.string(),
      type: z.union([z.string(), ArrayType]),
      signer: z.boolean().exactOptional(),
      optional: z.boolean().exactOptional(),
      labelKind: z.string().exactOptional(),
      from: z.string().exactOptional(),
      default: Bound.exactOptional(),
      new: z.literal(true).exactOptional(),
      rank: z.enum(["higher", "lower"]).exactOptional(),
      display: z
        .object({
          amount: z
            .union([z.object({ mint: z.string() }), z.object({ decimals: z.string() })])
            .exactOptional(),
        })
        .exactOptional(),
    })
  ),
  outputs: z.array(
    z.object({
      name: z.string(),
      type: z.union([z.string(), ArrayType]),
      labelKind: z.string().exactOptional(),
      display: z.object({ amount: z.object({ mint: z.string() }).exactOptional() }).exactOptional(),
    })
  ),
  display: z.string(),
  landedOutputs: z
    .array(
      z.object({
        name: z.string(),
        type: z.string(),
        display: z
          .object({ amount: z.object({ mint: z.string() }).exactOptional() })
          .exactOptional(),
      })
    )
    .exactOptional(),
  keywords: z.array(z.string()).exactOptional(),
  postConditions: z.array(z.looseObject({ message: z.string().exactOptional() })),
});
const Implementation = z.object({
  id: z.string(),
  version: z.string(),
  implements: z.string(),
  applies: z.array(z.record(z.string(), z.unknown())).exactOptional(),
  reads: z.record(z.string(), z.string()).exactOptional(),
});
const List = z.object({
  id: z.string(),
  labels: z.array(z.object({ address: z.string(), label: z.string(), kind: z.string() })),
});

export const DEFINITIONS: ReadonlyMap<string, InterfaceDefinition> = new Map(
  Object.values(INTERFACES).map((file) => {
    const definition = InterfaceFile.parse(file);
    return [definition.id, definition];
  })
);

function implementations(): Map<string, OfferedImplementation[]> {
  const parsed = Object.values(IMPLEMENTATIONS).map((file) => Implementation.parse(file));
  const groups = new Map<string, OfferedImplementation[]>();
  for (const implementation of parsed) {
    const id = implementation.implements.split("@")[0] ?? "";
    groups.set(id, [
      ...(groups.get(id) ?? []),
      { id: implementation.id, version: implementation.version },
    ]);
  }

  return groups;
}

function lists(): Map<string, LabelEntry[]> {
  return new Map(
    Object.values(ASSETS).map((file) => {
      const list = List.parse(file);
      return [list.id, list.labels];
    })
  );
}

/// Each implementation with its `applies` checks and its read bindings.
export const IMPLEMENTATION_DOCUMENTS = Object.values(IMPLEMENTATIONS).map((file) =>
  Implementation.parse(file)
);

export const OFFERED: Offered = {
  definitions: DEFINITIONS,
  implementations: implementations(),
  lists: lists(),
  organizations: ["chewing.glass"],
};

export function definition(id: string): InterfaceDefinition {
  const found = DEFINITIONS.get(id);
  if (found === undefined) throw new Error(`no definition ${id}`);
  return found;
}

export function testContext(
  overrides: Partial<CommandWallet> = {},
  scope: Scope = { kind: "wallet" },
  matches: ReadonlyMap<string, readonly string[]> = new Map(),
  recent: readonly string[] = [],
  offered: Offered = OFFERED
): CommandContext {
  return {
    wallet: testWallet({ offered, ...overrides }),
    offered,
    scope,
    matches,
    fits: new Map(),
    quotes: NO_QUOTES,
    lookups: NO_LOOKUPS,
    recent,
  };
}
