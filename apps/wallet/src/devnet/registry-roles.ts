// The authority that signs each registry admin interface, and the offer without the ones that the
// acting vault holds no authority for. The registry builder's recipes cannot state these signers
// as `applies` checks, so the wallet reads them from the registry's listing, which it reads anyway.

import type { Registry } from "@intents/client/service";
import type { Offered } from "@intents/command/model/offered";

/// `admin`: the registry's admin. `gatedAdmin`: the admin while the registry gates organizations,
/// else anyone. `organization`: an organization's authority, such as a list's owner. `approve` and
/// `update`: an index's approve and update authority. `pause`: either definition pause role, because
/// both pause. `pauseAdmin`: the definition pause admin.
export type RegistryAuthority =
  | "admin"
  | "gatedAdmin"
  | "organization"
  | "approve"
  | "update"
  | "pause"
  | "pauseAdmin";

export const REGISTRY_AUTHORITIES: Readonly<Record<string, RegistryAuthority>> = {
  "solana.org/registry.setAdmin": "admin",
  "solana.org/registry.setOrganizationsGated": "admin",
  "solana.org/registry.createOrganization": "gatedAdmin",
  "solana.org/registry.setAuthority": "organization",
  "solana.org/registry.addLabels": "organization",
  "solana.org/registry.removeLabels": "organization",
  "solana.org/registry.approve": "approve",
  "solana.org/registry.unapprove": "approve",
  "solana.org/registry.setApprovalPolicy": "approve",
  "solana.org/registry.setHead": "update",
  "solana.org/registry.deprecate": "update",
  "solana.org/registry.undeprecate": "update",
  "solana.org/registry.remove": "update",
  "solana.org/registry.publish": "update",
  "solana.org/registry.setDefinitionPaused": "pause",
  "solana.org/registry.setDefinitionPauseAuthority": "pauseAdmin",
};

/// Whether `vault` holds the authority anywhere in the registry. An index's authority counts for
/// every index, because the command names its index only later.
export function holds(registry: Registry, vault: string, authority: RegistryAuthority): boolean {
  const indexes = [...registry.interfaces, ...registry.implementations, ...registry.circuits];
  switch (authority) {
    case "admin":
      return registry.config?.admin === vault;
    case "gatedAdmin":
      return registry.config?.organizationsGated !== true || registry.config.admin === vault;
    case "organization":
      return registry.organizations.some((organization) => organization.authority === vault);
    case "approve":
      return registry.interfaces.some((listed) => listed.approveAuthority === vault);
    case "update":
      return indexes.some((listed) => listed.updateAuthority === vault);
    case "pause":
      return [
        registry.config?.definitionPauseAuthority,
        registry.config?.definitionPauseAdmin,
      ].includes(vault);
    case "pauseAdmin":
      return registry.config?.definitionPauseAdmin === vault;
  }
}

/// The first text of a new bunker, which the page writes. In the command bar it would name the
/// bunker that already acts, and open none.
const PAGE_ONLY: ReadonlySet<string> = new Set(["solana.org/bunker.open"]);

/// The offer without the interfaces that only a page runs, and without each registry admin
/// interface whose authority `vault` does not hold.
export function signableOffer(offered: Offered, registry: Registry, vault: string): Offered {
  const signable = ([id]: [string, unknown]) => {
    if (PAGE_ONLY.has(id)) return false;

    const authority = REGISTRY_AUTHORITIES[id];
    return authority === undefined || holds(registry, vault, authority);
  };
  return { ...offered, definitions: new Map([...offered.definitions].filter(signable)) };
}
