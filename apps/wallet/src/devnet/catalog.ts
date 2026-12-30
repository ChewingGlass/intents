// The registry's catalog for the scope page and onboarding: the listing, every listed interface's
// document, each approved implementation's document and each publisher's profile. The documents
// are kept across reloads (`documents.ts`), so the catalog reads them once. A profile or an
// implementation document that does not load leaves its part out. The interface documents decide
// which actions pay out, so a catalog without them is refused.

import type { ImplementationDefinition, Registry } from "@intents/client/service";
import { useQuery } from "@tanstack/react-query";

import { service } from "@/devnet/config";
import { implementationDocument, interfaceDocuments, registryListing } from "@/devnet/documents";
import { serviceCall } from "@/devnet/service-call";
import { type Catalog, catalogOf, type PublisherProfile } from "@/model/publisher-catalog";

export const CATALOG_KEY = ["scope-catalog"] as const;

type Implemented = [string, { implements: string; schedulable: boolean }];

/// A schedule's text renders the action, which only a static or program recipe that runs through
/// `execute` builds again later.
const schedulable = (document: ImplementationDefinition): boolean =>
  (document.recipe.kind === "static" || document.recipe.kind === "program") &&
  !("runs" in document && document.runs === "direct");

async function implementsOf(listing: Registry): Promise<Implemented[]> {
  const read = await Promise.all(
    listing.implementations.flatMap((listed) =>
      listed.approved && listed.shown !== null
        ? [
            implementationDocument(listed.id, listed.shown)
              .then(
                (document): Implemented => [
                  listed.id,
                  { implements: document.implements, schedulable: schedulable(document) },
                ]
              )
              .catch(() => null),
          ]
        : []
    )
  );

  return read.flatMap((entry) => (entry === null ? [] : [entry]));
}

async function profilesOf(listing: Registry): Promise<[string, PublisherProfile][]> {
  const read = await Promise.all(
    listing.organizations.map((organization) =>
      serviceCall(() => service.organization(organization.name))
        .then((summary): [string, PublisherProfile] | null =>
          summary.profile === null
            ? null
            : [
                organization.name,
                {
                  displayName: summary.profile.name,
                  ...(summary.profile.description === null
                    ? {}
                    : { description: summary.profile.description }),
                  programs: summary.profile.programs,
                },
              ]
        )
        .catch(() => null)
    )
  );

  return read.flatMap((entry) => (entry === null ? [] : [entry]));
}

export async function readCatalog(): Promise<Catalog> {
  const listing = await registryListing();
  const references = listing.interfaces.flatMap((listed) =>
    listed.shown === null ? [] : [`${listed.id}@${listed.shown}`]
  );
  const names = listing.organizations.map((organization) => organization.name);
  const definitions = await interfaceDocuments(references, names);

  return catalogOf(listing, {
    interfaces: new Map(definitions.map((definition) => [definition.id, definition])),
    implementations: new Map(await implementsOf(listing)),
    profiles: new Map(await profilesOf(listing)),
  });
}

export function useCatalog() {
  return useQuery({ queryKey: CATALOG_KEY, queryFn: readCatalog, staleTime: 60_000, retry: 3 });
}
