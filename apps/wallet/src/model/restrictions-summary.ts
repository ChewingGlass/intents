// What a publisher's providers state about who may use them, in one or two sentences. Only what
// the documents state shows. A provider that states nothing adds nothing, and never reads as "no
// restrictions". A long list of countries shows as a count, and the page discloses the names.

import { stricterRestrictions } from "@intents/client/restrictions";
import type { Restrictions } from "@intents/client/service";

import type { CatalogProvider } from "@/model/publisher-catalog";

const MAX_NAMED_COUNTRIES = 3;

export interface RestrictionLine {
  text: string;
  countedCountries: readonly string[];
}

/// The English name of a region code, or the code when the runtime does not know it.
export function countryName(code: string): string {
  try {
    return new Intl.DisplayNames(["en"], { type: "region" }).of(code) ?? code;
  } catch {
    return code;
  }
}

function countriesLine(
  codes: readonly string[],
  sentence: (countries: string) => string
): RestrictionLine {
  const names = codes.map(countryName).sort((left, right) => left.localeCompare(right, "en"));
  if (names.length <= MAX_NAMED_COUNTRIES)
    return {
      text: sentence(new Intl.ListFormat("en", { type: "conjunction" }).format(names)),
      countedCountries: [],
    };

  return { text: sentence(`${names.length} countries`), countedCountries: names };
}

/// The summary of `providers`, or `null` when none of them states a restriction.
export function restrictionsSummary(
  providers: readonly CatalogProvider[]
): RestrictionLine[] | null {
  const stated = providers
    .map((provider) => provider.restrictions)
    .filter((one): one is Restrictions => one !== null)
    .reduce<Restrictions>(stricterRestrictions, "notStated");
  if (stated === "notStated") return null;

  const lines = [
    ...(stated.prohibited.length === 0
      ? []
      : [
          countriesLine(
            stated.prohibited,
            (countries) => `Some actions are not available in ${countries}.`
          ),
        ]),
    ...(stated.qualifiedOnly.length === 0
      ? []
      : [
          countriesLine(
            stated.qualifiedOnly,
            (countries) => `Some are only for qualified investors in ${countries}.`
          ),
        ]),
    ...(stated.requiresKyc === true || stated.requiresKyb === true
      ? [{ text: "Some need an identity check.", countedCountries: [] }]
      : []),
  ];

  return lines.length === 0 ? null : lines;
}
