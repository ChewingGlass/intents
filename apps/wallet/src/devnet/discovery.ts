// What the registry offers this vault: each interface that has an approved implementation, each
// approved implementation, and a generic action for each interface that no curated action covers.
// A published version never changes, so the page reads each definition once (`documents`).

import { ACTIONS, withoutVersion } from "@/data";
import { interfaceDocument, registryListing } from "@/devnet/documents";
import { type GenericAction, genericAction, type Offered } from "@/generic";
import { LIQUID_STAKE_INTERFACE } from "@/positions";

/// The interfaces that a curated action or form covers, and the votes, which name a stored
/// proposal that a form cannot pick.
const COVERED = new Set([
  ...ACTIONS.map((action) => withoutVersion(action.interface)),
  withoutVersion(LIQUID_STAKE_INTERFACE),
  "chewing.glass/multisig.create",
  "chewing.glass/multisig.approveConfig",
  "chewing.glass/multisig.executeConfig",
]);

export async function discover(): Promise<Offered> {
  const registry = await registryListing();
  const approved = registry.implementations.filter(
    (implementation) => implementation.approved && implementation.deprecation === null
  );
  const interfaces = new Set(
    approved.flatMap((implementation) =>
      implementation.interface === null ? [] : [implementation.interface]
    )
  );
  const uncovered = registry.interfaces.filter(
    (listed) => interfaces.has(listed.id) && !COVERED.has(listed.id) && listed.shown !== null
  );
  const definitions = await Promise.all(
    uncovered.map((listed) => interfaceDocument(listed.id, listed.shown ?? ""))
  );
  const generic = definitions
    .filter((definition) => definition.read !== true)
    .map(genericAction)
    .filter((action): action is GenericAction => action !== null)
    .sort((a, b) => a.title.localeCompare(b.title));

  return {
    interfaces,
    implementations: new Set(approved.map((implementation) => implementation.id)),
    generic,
  };
}
