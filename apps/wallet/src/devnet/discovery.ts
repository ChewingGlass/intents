// What the registry offers this vault: each interface that has an approved implementation, each
// approved implementation, the definitions that the command line reads its grammar from, and a
// generic action for each interface that no curated action covers.
// A published version never changes, so the page reads each definition once (`documents`).

import { COVERED, CURATED } from "@/data";
import { interfaceDocument, registryListing } from "@/devnet/documents";
import { organizationOf } from "@/devnet/organizations";
import { type GenericAction, genericAction, type Offered } from "@/generic";

/// Only the documents of `organizations` count, so two publishers of the same verb never mix.
export async function discover(organizations: readonly string[]): Promise<Offered> {
  const registry = await registryListing();
  const chosen = (id: string) => organizations.includes(organizationOf(id));
  const approved = registry.implementations.filter(
    (implementation) =>
      implementation.approved &&
      implementation.deprecation === null &&
      chosen(implementation.id) &&
      (implementation.interface === null || chosen(implementation.interface))
  );
  const interfaces = new Set(
    approved.flatMap((implementation) =>
      implementation.interface === null ? [] : [implementation.interface]
    )
  );
  const read = registry.interfaces.filter(
    (listed) =>
      interfaces.has(listed.id) &&
      (CURATED.has(listed.id) || !COVERED.has(listed.id)) &&
      listed.shown !== null
  );
  const definitions = await Promise.all(
    read.map((listed) => interfaceDocument(listed.id, listed.shown ?? ""))
  );
  const generic = definitions
    .filter((definition) => !COVERED.has(definition.id) && definition.read !== true)
    .map(genericAction)
    .filter((action): action is GenericAction => action !== null)
    .sort((a, b) => a.title.localeCompare(b.title));

  return {
    interfaces,
    implementations: new Set(approved.map((implementation) => implementation.id)),
    definitions: new Map(definitions.map((definition) => [definition.id, definition])),
    generic,
    organizations: registry.organizations.map((organization) => organization.name),
  };
}
