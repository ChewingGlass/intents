// The definitions tree of `definitions`, as the generated walks read it: each interface as
// the registry serves it, its approved implementations and its `examples`, and each implementation
// document. The registry serves no `examples`, because they are not part of the document.

import type { InterfaceDefinition, PostCondition, ReadBinding } from "@intents/client/service";
import { z } from "zod";

import type { OfferedImplementation } from "#/model/offered";
import { InterfaceFile } from "#/test/definitions";

const INTERFACES = import.meta.glob("../../../../definitions/*/compiled/interfaces/**/*.json", {
  eager: true,
  import: "default",
});
const IMPLEMENTATIONS = import.meta.glob(
  "../../../../definitions/*/compiled/implementations/**/*.json",
  {
    eager: true,
    import: "default",
  }
);

const ExampleValue = z.union([z.string(), z.array(z.string())]);
/// A sentence prints a list with commas, so a list reads as that text.
const ExampleOutput = z.union([
  z.string(),
  z.array(z.string()).transform((items) => items.join(", ")),
]);
const ExampleFile = z.object({
  inputs: z.record(z.string(), ExampleValue),
  outputs: z.record(z.string(), ExampleOutput).exactOptional(),
  implementation: z.string().exactOptional(),
  sentence: z.string(),
});
const Annotations = z.object({
  index: z.object({ approvals: z.record(z.string(), z.array(z.string())) }).exactOptional(),
  examples: z.array(ExampleFile).exactOptional(),
});
const Bound = z.union([z.string(), z.number(), z.boolean(), z.array(z.string())]);
const ImplementationFile = z.object({
  id: z.string(),
  version: z.string(),
  implements: z.string(),
  reads: z
    .record(
      z.string(),
      z.union([
        z.string(),
        z.object({ implementation: z.string(), inputs: z.record(z.string(), Bound) }),
      ])
    )
    .exactOptional(),
  postConditions: z.array(z.looseObject({ message: z.string().exactOptional() })).exactOptional(),
});

export type ExampleValue = z.infer<typeof ExampleValue>;
export type Example = z.infer<typeof ExampleFile>;

export interface TreeInterface {
  definition: InterfaceDefinition;
  approved: OfferedImplementation[];
  examples: Example[];
}

export interface TreeImplementation {
  id: string;
  version: string;
  reads?: Record<string, string | ReadBinding>;
  postConditions?: PostCondition[];
}

export interface DefinitionsTree {
  interfaces: ReadonlyMap<string, TreeInterface>;
  implementations: ReadonlyMap<string, TreeImplementation>;
}

function treeInterface(file: unknown): TreeInterface {
  const definition = InterfaceFile.parse(file);
  const annotations = Annotations.parse(file);
  const approvals = Object.entries(annotations.index?.approvals ?? {});
  const approved = approvals.flatMap(([id, versions]) =>
    versions.slice(0, 1).map((version) => ({ id, version }))
  );

  return { definition, approved, examples: annotations.examples ?? [] };
}

function treeImplementation(file: unknown): TreeImplementation {
  const { id, version, reads, postConditions } = ImplementationFile.parse(file);
  return {
    id,
    version,
    ...(reads === undefined ? {} : { reads }),
    ...(postConditions === undefined ? {} : { postConditions }),
  };
}

export const TREE: DefinitionsTree = {
  interfaces: new Map(
    Object.values(INTERFACES)
      .map(treeInterface)
      .map((entry) => [entry.definition.id, entry])
  ),
  implementations: new Map(
    Object.values(IMPLEMENTATIONS)
      .map(treeImplementation)
      .map((entry) => [entry.id, entry])
  ),
};
