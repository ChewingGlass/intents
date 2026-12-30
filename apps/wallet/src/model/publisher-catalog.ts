// What the registry publishes, in the words that the scope page shows: each publisher, the actions
// that its interfaces define, and the providers that implement them. The catalog reads the
// registry listing, the documents that the page loaded, and each publisher's profile.

import type {
  InterfaceDefinition,
  ListedImplementation,
  Registry,
  Restrictions,
} from "@intents/client/service";
import { implementationName } from "@intents/command/model/actions";

import { majorOf, organizationOf, type ScopeCandidate } from "@/model/scope-rule";

/// What a publisher states about itself, from the service's organization summary. `programs` holds
/// the display name of each program by its `programName`.
export interface PublisherProfile {
  displayName?: string;
  description?: string;
  programs?: Readonly<Record<string, string>>;
}

/// One approved implementation of an action.
export interface CatalogProvider {
  candidate: ScopeCandidate;
  publisher: string;
  /// The provider in plain words, such as "Orca whirlpools".
  name: string;
  /// `null` when the listing did not read the shown version.
  restrictions: Restrictions | null;
  /// Whether a schedule can state its intents: a static or program recipe that runs through
  /// `execute`. Unknown when the page did not read the implementation's document.
  schedulable?: boolean;
}

/// One interface that has an approved implementation.
export interface CatalogAction {
  id: string;
  publisher: string;
  major: number;
  /// Each major that a version not removed has, the head's major first.
  majors: readonly number[];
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
  /// The rules that every new bunker starts with, or `null` before the registry admin writes them.
  defaults: readonly string[] | null;
}

/// The documents that the page has loaded, by id without a version.
export interface CatalogDocuments {
  interfaces: ReadonlyMap<string, InterfaceDefinition>;
  /// The `implements` reference of each implementation, and whether a schedule can state its intents.
  implementations: ReadonlyMap<string, { implements: string; schedulable?: boolean }>;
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
  labels: "Labels",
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

/// The words of an action's title before its first value, such as "Send" for "Send … to …".
export const shortTitleOf = (action: CatalogAction): string =>
  action.title.split("…")[0]?.trim() || action.family;

/// The action as a noun inside a sentence, such as "send" in "Each send waits 1 hour.".
export const actionNoun = (action: CatalogAction): string => {
  const short = shortTitleOf(action);

  return `${short.charAt(0).toLowerCase()}${short.slice(1)}`;
};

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

/// The provider in the words of its publisher's profile, such as "Orca Whirlpools", else from its
/// id, such as "Orca whirlpools".
function providerName(
  listed: ListedImplementation & { interface: string },
  profile?: PublisherProfile
) {
  const shown = profile?.programs?.[listed.programName];

  return shown ?? capitalized(implementationName(listed.id, listed.interface) || nameOf(listed.id));
}

function providersOf(listing: Registry, documents: CatalogDocuments): CatalogProvider[] {
  const shownOf = new Map(listing.interfaces.map((listed) => [listed.id, listed.shown]));

  return listing.implementations.filter(approvedOf).map((listed) => {
    const document = documents.implementations.get(listed.id);
    const profile = documents.profiles?.get(organizationOf(listed.id));

    return {
      candidate: {
        id: listed.id,
        version: listed.shown,
        interfaceId: listed.interface,
        interfaceMajor: interfaceMajor(document?.implements, shownOf.get(listed.interface) ?? null),
      },
      publisher: organizationOf(listed.id),
      name: providerName(listed, profile),
      restrictions: listed.restrictions,
      ...(document?.schedulable === undefined ? {} : { schedulable: document.schedulable }),
    };
  });
}

/// Each major of the versions of `listed` that are not removed, the shown version's major first and
/// then the newest first.
function majorsOf(listed: Registry["interfaces"][number]): number[] {
  const kept = listed.versions
    .filter((entry) => !entry.removed)
    .map((entry) => majorOf(entry.version));
  const shown = listed.shown === null ? [] : [majorOf(listed.shown)];

  return [...new Set([...shown, ...kept.sort((one, other) => other - one)])];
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
        majors: majorsOf(listed),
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
    defaults: listing.scopeDefaults?.rules ?? null,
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
