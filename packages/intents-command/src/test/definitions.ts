// The solana.org and chewing.glass definitions from `definitions`, and the devnet assets list, as
// the registry serves them, and a command context that offers every interface.

import type { InterfaceDefinition, LabelEntry } from "@intents/client/service";
import { z } from "zod";

import type { CommandContext, Scope } from "#/context";
import { NO_LOOKUPS } from "#/lookups";
import type { Offered, OfferedImplementation } from "#/model/offered";
import type { CommandWallet } from "#/model/wallet";
import { NO_PROBES } from "#/probes";
import { NO_QUOTES } from "#/quotes";
import { testWallet } from "#/test/wallet";

const INTERFACES = import.meta.glob(
  "../../../../definitions/{solana.org,chewing.glass}/compiled/interfaces/**/*.json",
  {
    eager: true,
    import: "default",
  }
);
const IMPLEMENTATIONS = import.meta.glob(
  "../../../../definitions/{solana.org,chewing.glass}/compiled/implementations/**/*.json",
  { eager: true, import: "default" }
);
/// `token.swap` 1.3.0 and its Orca implementations, whose interface states the pool.
const SWAP_1X_INTERFACES = import.meta.glob(
  "../../../../fixtures/definitions/swap-1.x/interfaces/**/*.json",
  { eager: true, import: "default" }
);
const SWAP_1X_IMPLEMENTATIONS = import.meta.glob(
  "../../../../fixtures/definitions/swap-1.x/implementations/**/*.json",
  { eager: true, import: "default" }
);
const ASSETS = import.meta.glob("../../../../devnet/labels/solana.org/assets.json", {
  eager: true,
  import: "default",
});

const ArrayType = z.object({ array: z.string() });
const Bound = z.union([z.string(), z.number(), z.boolean(), z.array(z.string())]);
/// An interface file of `definitions`, with the fields that the registry serves.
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
      from: z.string().exactOptional(),
      display: z.object({ amount: z.object({ mint: z.string() }).exactOptional() }).exactOptional(),
    })
  ),
  display: z.string(),
  measuredOutputs: z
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
const BoundValue = z.union([z.string(), z.number(), z.boolean(), z.array(z.string())]);
/// A binding can be an object that binds the read's inputs.
const ReadBinding = z.union([
  z.string(),
  z.object({ implementation: z.string(), inputs: z.record(z.string(), BoundValue) }),
]);
const OwnInput = z.object({
  name: z.string(),
  type: z.union([z.string(), z.object({ array: z.string() })]),
  optional: z.literal(true),
  labelKind: z.string().exactOptional(),
  from: z.string().exactOptional(),
});
const Implementation = z.object({
  id: z.string(),
  version: z.string(),
  implements: z.string(),
  applies: z.array(z.record(z.string(), z.unknown())).exactOptional(),
  reads: z.record(z.string(), ReadBinding).exactOptional(),
  inputs: z.array(OwnInput).exactOptional(),
});
const List = z.object({
  id: z.string(),
  labels: z.array(z.object({ address: z.string(), label: z.string(), kind: z.string() })),
});

const definitionsOf = (files: Record<string, unknown>): Map<string, InterfaceDefinition> =>
  new Map(
    Object.values(files).map((file) => {
      const definition = InterfaceFile.parse(file);
      return [definition.id, definition];
    })
  );

export const DEFINITIONS: ReadonlyMap<string, InterfaceDefinition> = definitionsOf(INTERFACES);

function implementations(
  parsed: z.infer<typeof Implementation>[]
): Map<string, OfferedImplementation[]> {
  const groups = new Map<string, OfferedImplementation[]>();
  for (const implementation of parsed) {
    const id = implementation.implements.split("@")[0] ?? "";
    const own = implementation.inputs ?? [];
    const offered = { id: implementation.id, version: implementation.version };
    groups.set(id, [
      ...(groups.get(id) ?? []),
      own.length === 0 ? offered : { ...offered, inputs: own },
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
  implementations: implementations(IMPLEMENTATION_DOCUMENTS),
  lists: lists(),
  organizations: ["solana.org", "chewing.glass"],
};

const SWAP_1X_DOCUMENTS = Object.values(SWAP_1X_IMPLEMENTATIONS).map((file) =>
  Implementation.parse(file)
);
const replaced = new Set(SWAP_1X_DOCUMENTS.map((document) => document.id));

/// The documents with `token.swap` 1.3.0's Orca implementations in place of 2.0.0's. A swap then
/// states its pool as an option of the interface.
export const SWAP_1X_IMPLEMENTATION_DOCUMENTS = [
  ...IMPLEMENTATION_DOCUMENTS.filter((document) => !replaced.has(document.id)),
  ...SWAP_1X_DOCUMENTS,
];

export const SWAP_1X_OFFERED: Offered = {
  ...OFFERED,
  definitions: new Map([...DEFINITIONS, ...definitionsOf(SWAP_1X_INTERFACES)]),
  implementations: implementations(SWAP_1X_IMPLEMENTATION_DOCUMENTS),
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
    probes: NO_PROBES,
    recent,
  };
}
