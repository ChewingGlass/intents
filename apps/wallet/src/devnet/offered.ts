// Reads what the registry offers this vault (`Offered`). Only the documents of the chosen
// organizations count, so two publishers of one verb never mix.

import type { InterfaceDefinition } from "@sdp/intents-client/service";
import type { Offered, OfferedImplementation } from "@sdp/intents-command/model/offered";

import { implementationDocument, interfaceDocuments, registryListing } from "@/devnet/documents";
import { organizationOf } from "@/devnet/organizations";
import { readLabelList } from "@/devnet/registry-labels";
import { signableOffer } from "@/devnet/registry-roles";

function grouped(entries: { interface: string; implementation: OfferedImplementation }[]) {
  const groups = new Map<string, OfferedImplementation[]>();
  for (const entry of entries) {
    groups.set(entry.interface, [...(groups.get(entry.interface) ?? []), entry.implementation]);
  }

  return groups;
}

async function listsOf(definitions: InterfaceDefinition[]) {
  const names = [...new Set(definitions.flatMap((definition) => definition.suggestions ?? []))];
  const read = await Promise.all(
    names.map(async (name) => [name, await readLabelList(name)] as const)
  );

  return new Map(read);
}

/// The implementation with its own inputs, which the command offers as options. A
/// document that does not load leaves the implementation without them.
async function withInputs(implementation: OfferedImplementation): Promise<OfferedImplementation> {
  const document = await implementationDocument(implementation.id, implementation.version).catch(
    () => null
  );
  const inputs = document?.inputs ?? [];
  return inputs.length === 0 ? implementation : { ...implementation, inputs };
}

/// `vault` acts, so a registry admin action that it holds no authority for is left out.
export async function discover(organizations: readonly string[], vault: string): Promise<Offered> {
  const registry = await registryListing();
  const chosen = (id: string) => organizations.includes(organizationOf(id));
  const approved = registry.implementations.flatMap((listed) =>
    listed.approved &&
    listed.deprecation === null &&
    !listed.paused &&
    listed.interface !== null &&
    listed.shown !== null &&
    chosen(listed.id) &&
    chosen(listed.interface)
      ? [{ interface: listed.interface, implementation: { id: listed.id, version: listed.shown } }]
      : []
  );
  const implementations = grouped(
    await Promise.all(
      approved.map(async (entry) => ({
        ...entry,
        implementation: await withInputs(entry.implementation),
      }))
    )
  );
  const references = registry.interfaces.flatMap((entry) =>
    implementations.has(entry.id) && entry.shown !== null ? [`${entry.id}@${entry.shown}`] : []
  );
  const names = registry.organizations.map((organization) => organization.name);
  const definitions = await interfaceDocuments(references, names);

  const offered = {
    definitions: new Map(definitions.map((definition) => [definition.id, definition])),
    implementations,
    lists: await listsOf(definitions),
    organizations: names,
    chosen: organizations,
  };
  return signableOffer(offered, registry, vault);
}
