// What the registry offers this vault: each interface with an approved implementation, its
// definition, the approved implementations, and the organizations' lists that suggest values.
// Only the documents of the chosen organizations count, so two publishers of one verb never mix.

import type { InterfaceDefinition, LabelEntry } from "@sdp/intents-client/service";

import { service } from "@/devnet/config";
import { interfaceDocument, registryListing } from "@/devnet/documents";
import { organizationOf } from "@/devnet/organizations";
import { serviceCall } from "@/devnet/service-call";

export interface OfferedImplementation {
  id: string;
  version: string;
}

export interface Offered {
  /// Each offered interface's definition, by id without a version, read interfaces too.
  definitions: ReadonlyMap<string, InterfaceDefinition>;
  /// The approved implementations of each interface, by the interface's id.
  implementations: ReadonlyMap<string, readonly OfferedImplementation[]>;
  /// The entries of each organization list that an interface names in `suggestions`.
  lists: ReadonlyMap<string, readonly LabelEntry[]>;
  /// Every organization that the registry lists, for the person to pick from.
  organizations: string[];
}

export const NOTHING_OFFERED: Offered = {
  definitions: new Map(),
  implementations: new Map(),
  lists: new Map(),
  organizations: [],
};

/// "chewing.glass/token.transfer@1.0.0" as "chewing.glass/token.transfer".
export function withoutVersion(reference: string): string {
  return reference.split("@")[0] ?? reference;
}

function grouped(entries: { interface: string; implementation: OfferedImplementation }[]) {
  const groups = new Map<string, OfferedImplementation[]>();
  for (const entry of entries) {
    groups.set(entry.interface, [...(groups.get(entry.interface) ?? []), entry.implementation]);
  }

  return groups;
}

/// The labels of the entries of `kind` in the chosen organizations' lists, by address. The first list
/// that labels an address wins.
export function labelsOfKind(offered: Offered, kind: string): Map<string, string> {
  const entries = [...offered.lists.values()].flat().filter((entry) => entry.kind === kind);

  return new Map(entries.reverse().map((entry) => [entry.address, entry.label]));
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
