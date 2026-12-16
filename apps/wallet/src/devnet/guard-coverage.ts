// The intents of a scope that the devnet scope guard does not limit, from the registry's listing and
// the implementation documents. A document that does not load counts as unguarded, because the page
// cannot tell what it writes.

import { DEVNET_VECTOR_PROGRAMS } from "@intents/client/vector-create-review";
import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-setup-review";

import { implementationDocument, registryListing } from "@/devnet/documents";
import {
  admittedBy,
  measuredPrograms,
  type UnguardedIntent,
  unguardedIntents,
} from "@/model/guard-coverage";

export async function unguardedIntentsOf(rules: readonly string[]): Promise<UnguardedIntent[]> {
  const listing = await registryListing();
  const admitted = new Map(
    rules
      .flatMap((rule) => admittedBy(rule, listing.implementations))
      .map((entry) => [entry.id, entry])
  );
  const read = await Promise.all(
    [...admitted.values()].map(async (entry) => ({
      id: entry.id,
      document: await implementationDocument(entry.id, entry.shown ?? "").catch(() => null),
    }))
  );
  const measured = measuredPrograms([
    DEVNET_VECTOR_PROGRAMS.vector,
    DEVNET_VECTOR_PROGRAMS.registry,
    SCOPE_GUARD_PROGRAM,
  ]);
  const documents = read.flatMap(({ document }) => (document === null ? [] : [document]));
  const unread = read.flatMap(({ id, document }) =>
    document === null ? [{ implementation: id, programs: [] }] : []
  );

  return [...unguardedIntents(documents, measured), ...unread];
}
