// Reads what the registry offers this vault (`Offered`). Only the documents of the chosen
// organizations count, so two publishers of one verb never mix.

import type { InterfaceDefinition } from "@sdp/intents-client/service";
import type { Offered, OfferedImplementation } from "@sdp/intents-command/model/offered";

import { service } from "@/devnet/config";
import { interfaceDocument, registryListing } from "@/devnet/documents";
import { organizationOf } from "@/devnet/organizations";
import { serviceCall } from "@/devnet/service-call";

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
    names.map(
      async (name) => [name, (await serviceCall(() => service.labelList(name))).entries] as const
    )
  );

  return new Map(read);
}

export async function discover(organizations: readonly string[]): Promise<Offered> {
  const registry = await registryListing();
  const chosen = (id: string) => organizations.includes(organizationOf(id));
  const approved = registry.implementations.flatMap((listed) =>
    listed.approved &&
    listed.deprecation === null &&
    listed.interface !== null &&
    listed.shown !== null &&
    chosen(listed.id) &&
    chosen(listed.interface)
      ? [{ interface: listed.interface, implementation: { id: listed.id, version: listed.shown } }]
      : []
  );
  const implementations = grouped(approved);
  const listed = registry.interfaces.filter(
    (entry) => implementations.has(entry.id) && entry.shown !== null
  );
  const definitions = await Promise.all(
    listed.map((entry) => interfaceDocument(entry.id, entry.shown ?? ""))
  );

  return {
    definitions: new Map(definitions.map((definition) => [definition.id, definition])),
    implementations,
    lists: await listsOf(definitions),
    organizations: registry.organizations.map((organization) => organization.name),
  };
}
