// What the registry offers this vault: each interface that has an approved implementation, each
// approved implementation, and a generic action for each interface that no curated action covers.
// A published version never changes, so the page reads each definition once.

import type { InterfaceDefinition } from "@sdp/intents-client/service";

import { ACTIONS, withoutVersion } from "@/data";
import { service } from "@/devnet/config";
import { serviceCall } from "@/devnet/service-call";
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
  const registry = await serviceCall(() => service.registry());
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
    uncovered.map((listed) =>
      serviceCall(() => service.interfaceVersion(listed.id, listed.shown ?? "")).then(
        (published): InterfaceDefinition => published.document
      )
    )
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
