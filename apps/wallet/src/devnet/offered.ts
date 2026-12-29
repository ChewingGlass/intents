// Reads what the registry offers this vault (`Offered`): the approved implementations that the
// governing scope permits, as the registry checks them (`model/scope-rule.ts`), with their
// interfaces. `blockedOffer` reads the others, so the command bar can say which publisher an
// action that the scope lacks comes from.

import type { InterfaceDefinition, Registry } from "@intents/client/service";
import type { Offered, OfferedImplementation } from "@intents/command/model/offered";

import { implementationDocument, interfaceDocuments, registryListing } from "@/devnet/documents";
import { readLabelList } from "@/devnet/registry-labels";
import { signableOffer } from "@/devnet/registry-roles";
import {
  deniedBy,
  majorOf,
  type ScopeCandidate,
  type ScopeRules,
  scopePermits,
} from "@/model/scope-rule";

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

/// An approved implementation with the major version that it implements and its own inputs, which
/// the command offers as options. A document that does not load leaves the implementation without
/// inputs, and takes the interface's shown major.
interface Approved {
  candidate: ScopeCandidate;
  implementation: OfferedImplementation;
}

async function approvedOf(registry: Registry): Promise<Approved[]> {
  const shownOf = new Map(registry.interfaces.map((listed) => [listed.id, listed.shown]));
  const listed = registry.implementations.flatMap((one) =>
    one.approved &&
    one.deprecation === null &&
    !one.paused &&
    one.interface !== null &&
    one.shown !== null
      ? [{ id: one.id, version: one.shown, interfaceId: one.interface }]
      : []
  );

  return Promise.all(
    listed.map(async ({ id, version, interfaceId }) => {
      const document = await implementationDocument(id, version).catch(() => null);
      const range = document?.implements.split("@")[1]?.replace("^", "");
      const inputs = document?.inputs ?? [];

      return {
        candidate: {
          id,
          version,
          interfaceId,
          interfaceMajor: majorOf(range ?? shownOf.get(interfaceId) ?? "0"),
        },
        implementation: inputs.length === 0 ? { id, version } : { id, version, inputs },
      };
    })
  );
}

async function offerOf(
  registry: Registry,
  approved: readonly Approved[],
  chosen: readonly string[]
): Promise<Offered> {
  const implementations = grouped(
    approved.map(({ candidate, implementation }) => ({
      interface: candidate.interfaceId,
      implementation,
    }))
  );
  const references = registry.interfaces.flatMap((entry) =>
    implementations.has(entry.id) && entry.shown !== null ? [`${entry.id}@${entry.shown}`] : []
  );
  const names = registry.organizations.map((organization) => organization.name);
  const definitions = await interfaceDocuments(references, names);

  return {
    definitions: new Map(definitions.map((definition) => [definition.id, definition])),
    implementations,
    lists: await listsOf(definitions),
    organizations: names,
    chosen,
  };
}

/// What the scope's `rules` let `vault` run: an allow entry permits it and no deny names it.
/// `chosen` ranks the publishers whose readings win when two of them fill a command equally. `vault`
/// acts, so a registry admin action that it holds no authority for is left out.
export async function discover(
  rules: ScopeRules,
  vault: string,
  chosen: readonly string[]
): Promise<Offered> {
  const registry = await registryListing();
  const approved = await approvedOf(registry);
  const permitted = approved.filter(({ candidate }) => scopePermits(rules, candidate));

  return signableOffer(await offerOf(registry, permitted, chosen), registry, vault);
}

/// The actions that the scope permits no implementation of, and the publishers of the
/// implementations that would run each one.
export interface BlockedOffer {
  offered: Offered;
  publishers: ReadonlyMap<string, readonly string[]>;
  /// The actions that a deny of the scope names, by interface id.
  denied: ReadonlySet<string>;
}

/// The actions outside `allowed`, the ids of the interfaces that the scope offers. `denies` are the
/// rules of the scope's denies.
export async function blockedOffer(
  allowed: ReadonlySet<string>,
  denies: readonly string[],
  vault: string
): Promise<BlockedOffer> {
  const registry = await registryListing();
  const approved = await approvedOf(registry);
  const blocked = approved.filter(({ candidate }) => !allowed.has(candidate.interfaceId));
  const publishers = new Map<string, string[]>();
  for (const { candidate } of blocked) {
    const publisher = candidate.id.split("/")[0] ?? "";
    const known = publishers.get(candidate.interfaceId) ?? [];
    if (!known.includes(publisher)) publishers.set(candidate.interfaceId, [...known, publisher]);
  }

  return {
    offered: signableOffer(await offerOf(registry, blocked, []), registry, vault),
    publishers,
    denied: new Set(
      blocked
        .filter(({ candidate }) => deniedBy(denies, candidate))
        .map(({ candidate }) => candidate.interfaceId)
    ),
  };
}
