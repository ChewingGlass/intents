// The registry's catalog for the scope page and onboarding: the listing, every listed interface's
// document and each approved implementation's document. The documents are kept across reloads
// (`documents.ts`), so the catalog reads them once.

import type { InterfaceDefinition, Restrictions } from "@intents/client/service";
import { useQuery } from "@tanstack/react-query";

import { implementationDocument, interfaceDocuments, registryListing } from "@/devnet/documents";
import { type Catalog, catalogOf } from "@/model/publisher-catalog";

export const CATALOG_KEY = ["scope-catalog"] as const;

async function readCatalog(): Promise<Catalog> {
  const listing = await registryListing();
  const references = listing.interfaces.flatMap((listed) =>
    listed.shown === null ? [] : [`${listed.id}@${listed.shown}`]
  );
  const names = listing.organizations.map((organization) => organization.name);
  const definitions: InterfaceDefinition[] = await interfaceDocuments(references, names).catch(
    () => []
  );
  const implementations = await Promise.all(
    listing.implementations.flatMap((listed) =>
      listed.approved && listed.shown !== null
        ? [
            implementationDocument(listed.id, listed.shown)
              .then(
                (document) =>
                  [
                    listed.id,
                    { implements: document.implements, restrictions: document.restrictions },
                  ] as [string, { implements: string; restrictions: Restrictions }]
              )
              .catch(() => null),
          ]
        : []
    )
  );

  return catalogOf(listing, {
    interfaces: new Map(definitions.map((definition) => [definition.id, definition])),
    implementations: new Map(implementations.flatMap((entry) => (entry === null ? [] : [entry]))),
  });
}

export function useCatalog() {
  return useQuery({ queryKey: CATALOG_KEY, queryFn: readCatalog, staleTime: 60_000 });
}
