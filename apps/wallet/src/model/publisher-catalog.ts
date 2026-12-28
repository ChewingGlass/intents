// What the registry publishes, in the words that the scope page shows: each publisher, the actions
// that its interfaces define, and the providers that implement them. The catalog reads only the
// registry listing and the documents that the page loaded. The service will later add a profile
// for each publisher (`PublisherProfile`), and the adapter takes it when it is there.

import type {
  InterfaceDefinition,
  ListedImplementation,
  Registry,
  Restrictions,
} from "@intents/client/service";
import { implementationName } from "@intents/command/model/actions";

import { majorOf, organizationOf, type ScopeCandidate } from "@/model/scope-rule";

/// What a publisher states about itself. The service does not serve it yet.
export interface PublisherProfile {
  displayName?: string;
  description?: string;
}

/// One approved implementation of an action.
export interface CatalogProvider {
  candidate: ScopeCandidate;
  publisher: string;
  /// The provider in plain words, such as "Orca whirlpools".
  name: string;
  /// `null` until the page loads the implementation's document.
  restrictions: Restrictions | null;
}

/// One interface that has an approved implementation.
export interface CatalogAction {
  id: string;
  publisher: string;
  major: number;
  /// The action in plain words, such as "Send … to …".
  title: string;
  /// The group of the action, such as "Tokens".
  family: string;
  approveNewVersions: boolean;
  providers: CatalogProvider[];
  /// `null` until the page loads the interface's document.
  definition: InterfaceDefinition | null;
}

export interface CatalogPublisher {
  name: string;
  /// The key that controls the publisher's registry organization.
  controller: string;
  profile: PublisherProfile | null;
  /// The actions whose interface the publisher defines.
  actions: CatalogAction[];
  /// The implementations that the publisher wrote, of its own interfaces or of others'.
  providers: CatalogProvider[];
}

export interface Catalog {
  publishers: CatalogPublisher[];
  actions: CatalogAction[];
}

/// The documents that the page has loaded, by id without a version.
export interface CatalogDocuments {
  interfaces: ReadonlyMap<string, InterfaceDefinition>;
  /// The `implements` reference and the restrictions of each implementation.
  implementations: ReadonlyMap<string, { implements: string; restrictions: Restrictions }>;
  profiles?: ReadonlyMap<string, PublisherProfile>;
}

const FAMILIES: Readonly<Record<string, string>> = {
  token: "Tokens",
  stake: "Staking",
  vault: "Vaults",
  liquidity: "Liquidity",
  multisig: "Multisigs",
  collectible: "Collectibles",
  private: "Private payments",
  scope: "Bunker settings",
  bunker: "Bunker settings",
  guard: "Bunker settings",
  vector: "Bunker settings",
  labels: "Contacts and names",
  registry: "Publishing",
  program: "Programs",
};

const nameOf = (id: string) => id.split("/")[1] ?? id;

const capitalized = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

export function familyOf(id: string): string {
  const [head = ""] = nameOf(id).split(".");

  return FAMILIES[head] ?? capitalized(head);
}

const REFERENCE = /\{(inputs|outputs)\.\w+\}/g;

/// The display with each value as "…", such as "Send … … to …" written as "Send … to …".
export function titleOf(id: string, definition: InterfaceDefinition | null): string {
  if (definition === null)
    return capitalized(
      nameOf(id)
        .replaceAll(".", " ")
        .replace(/([A-Z])/g, " $1")
        .toLowerCase()
    );

  return definition.display
    .replace(REFERENCE, "…")
    .replace(/…(\s+…)+/g, "…")
    .replace(/\s+/g, " ")
    .trim();
}

const approvedOf = (
  listed: ListedImplementation
): listed is ListedImplementation & {
  interface: string;
  shown: string;
} =>
  listed.approved &&
  listed.deprecation === null &&
  !listed.paused &&
  listed.interface !== null &&
  listed.shown !== null;

/// The major version that the implementation implements: from its document, or else from the
/// interface's shown version.
function interfaceMajor(implements_: string | undefined, fallback: string | null): number {
  const range = implements_?.split("@")[1]?.replace("^", "");

  return majorOf(range ?? fallback ?? "0");
}

function providersOf(listing: Registry, documents: CatalogDocuments): CatalogProvider[] {
  const shownOf = new Map(listing.interfaces.map((listed) => [listed.id, listed.shown]));

  return listing.implementations.filter(approvedOf).map((listed) => {
    const document = documents.implementations.get(listed.id);

    return {
      candidate: {
        id: listed.id,
        version: listed.shown,
        interfaceId: listed.interface,
        interfaceMajor: interfaceMajor(document?.implements, shownOf.get(listed.interface) ?? null),
      },
      publisher: organizationOf(listed.id),
      name: capitalized(implementationName(listed.id, listed.interface) || nameOf(listed.id)),
      restrictions: document?.restrictions ?? null,
    };
  });
}

/// The catalog of `listing`. An interface without an approved implementation, and a read
/// interface, offer no action, so the catalog leaves them out.
export function catalogOf(listing: Registry, documents: CatalogDocuments): Catalog {
  const providers = providersOf(listing, documents);
  const actions = listing.interfaces.flatMap((listed): CatalogAction[] => {
    const definition = documents.interfaces.get(listed.id) ?? null;
    const own = providers.filter((provider) => provider.candidate.interfaceId === listed.id);
    if (own.length === 0 || definition?.read === true || listed.shown === null) return [];

    return [
      {
        id: listed.id,
        publisher: organizationOf(listed.id),
        major: majorOf(listed.shown),
        title: titleOf(listed.id, definition),
        family: familyOf(listed.id),
        approveNewVersions: listed.approveNewVersions,
        providers: own,
        definition,
      },
    ];
  });
  const actionIds = new Set(actions.map((action) => action.id));

  return {
    actions,
    publishers: listing.organizations.map((organization) => ({
      name: organization.name,
      controller: organization.authority,
      profile: documents.profiles?.get(organization.name) ?? null,
      actions: actions.filter((action) => action.publisher === organization.name),
      providers: providers.filter(
        (provider) =>
          provider.publisher === organization.name && actionIds.has(provider.candidate.interfaceId)
      ),
    })),
  };
}

/// Every provider of the catalog's actions.
export const catalogProviders = (catalog: Catalog): CatalogProvider[] =>
  catalog.actions.flatMap((action) => action.providers);

/// The families of a publisher's actions, the largest first, such as "tokens, staking and vaults".
export function familiesText(providers: readonly CatalogProvider[], actions: Catalog["actions"]) {
  const familyOfAction = new Map(actions.map((action) => [action.id, action.family]));
  const counts = new Map<string, number>();
  for (const provider of providers) {
    const family = familyOfAction.get(provider.candidate.interfaceId);
    if (family !== undefined) counts.set(family, (counts.get(family) ?? 0) + 1);
  }

  const names = [...counts.entries()]
    .sort((left, right) => right[1] - left[1])
    .map(([family]) => family.toLowerCase());
  const shown = names.slice(0, 3);
  const more = names.length > shown.length ? " and more" : "";
  const listed =
    shown.length <= 1 || more !== ""
      ? shown.join(", ")
      : `${shown.slice(0, -1).join(", ")} and ${shown.at(-1)}`;

  return `${listed}${more}`;
}
