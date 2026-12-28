// What a publisher's providers state about who may use them, in one or two sentences. Only what
// the documents state shows. A provider that states nothing adds nothing, and never reads as "no
// restrictions".

import { stricterRestrictions } from "@intents/client/restrictions";
import type { Restrictions } from "@intents/client/service";

import type { CatalogProvider } from "@/model/publisher-catalog";

const listed = (codes: readonly string[]) => codes.join(", ");

/// The summary of `providers`, or `null` when none of them states a restriction.
export function restrictionsSummary(providers: readonly CatalogProvider[]): string | null {
  const stated = providers
    .map((provider) => provider.restrictions)
    .filter((one): one is Restrictions => one !== null)
    .reduce<Restrictions>(stricterRestrictions, "notStated");
  if (stated === "notStated") return null;

  const sentences = [
    ...(stated.prohibited.length === 0
      ? []
      : [`Some actions are not available in ${listed(stated.prohibited)}.`]),
    ...(stated.qualifiedOnly.length === 0
      ? []
      : [`Some are only for qualified investors in ${listed(stated.qualifiedOnly)}.`]),
    ...(stated.requiresKyc === true || stated.requiresKyb === true
      ? ["Some need an identity check."]
      : []),
  ];

  return sentences.length === 0 ? null : sentences.join(" ");
}
