// What a scope restricts, in plain words: one row for each deny, and one row for each set of limits
// that restrictions share, such as the labeled addresses limit of every send. Each row names the
// texts that remove it, or none when the page can write neither a limit's text nor the stored hash.

import { allowedRows } from "@/model/allowed-rows";
import { labeledWords, limitsSentence } from "@/model/limit-words";
import type { Catalog } from "@/model/publisher-catalog";
import { RECIPIENT_KIND } from "@/model/recipients";
import { type HeldEntry, heldRestrictionText } from "@/model/send-limits";

export interface RestrictionRow {
  title: string;
  detail: string;
  /// The entry texts that a narrowing removes, or `null` when the page cannot write one of them.
  remove: readonly string[] | null;
}

const IN_LABEL_BOOK = 5;
const RECIPIENT = "to";

/// The kind of the label book limit that alone limits each send of `restriction`, or `undefined`
/// when the restriction has other limits.
function onlyLabeled(restriction: HeldEntry): string | undefined {
  const [limit, ...others] = restriction.limits;
  const labeled = limit?.name === RECIPIENT && limit.operator === IN_LABEL_BOOK;

  return labeled && others.length === 0 ? (limit.value ?? undefined) : undefined;
}

const ruleTitle = (rule: string, catalog: Catalog) =>
  allowedRows([rule], catalog)[0]?.title ?? rule;

/// The text that removes `restriction`: the text that added it, or its stored hash when the page
/// cannot write that text.
const removalText = (restriction: HeldEntry): string | null =>
  heldRestrictionText(restriction) ??
  (restriction.hash === undefined ? null : `limit:${restriction.rule} entry ${restriction.hash}`);

const removalOf = (restrictions: readonly HeldEntry[]): readonly string[] | null => {
  const texts = restrictions.map(removalText);

  return texts.every((text) => text !== null) ? texts : null;
};

function denyRow(deny: HeldEntry, catalog: Catalog): RestrictionRow {
  return {
    title: `Blocked: ${ruleTitle(deny.rule, catalog)}`,
    detail: "Refused whichever rule allows it.",
    remove: removalOf([deny]),
  };
}

/// The words of a title before its first value, such as "Send" for "Send … to …".
const shortTitle = (title: string) => title.split("…")[0]?.trim() || title;

function limitRow(group: readonly HeldEntry[], catalog: Catalog): RestrictionRow {
  const [first] = group;
  const labeled = first === undefined ? null : onlyLabeled(first);
  const titles = [
    ...new Set(group.map((restriction) => shortTitle(ruleTitle(restriction.rule, catalog)))),
  ];

  return {
    title:
      first === undefined || labeled !== undefined
        ? `Sends go only to ${labeledWords(labeled ?? RECIPIENT_KIND)}`
        : limitsSentence(first.limits),
    detail: `For ${new Intl.ListFormat("en", { type: "conjunction" }).format(titles)}.`,
    remove: removalOf(group),
  };
}

/// The rows of `restrictions`. Restrictions with the same limits share a row.
export function restrictionRows(
  restrictions: readonly HeldEntry[],
  catalog: Catalog
): RestrictionRow[] {
  const denies = restrictions.filter(({ limits }) => limits.length === 0);
  const limited = restrictions.filter(({ limits }) => limits.length > 0);
  const sentences = [...new Set(limited.map(({ limits }) => limitsSentence(limits)))];
  const groups = sentences.map((sentence) =>
    limited.filter(({ limits }) => limitsSentence(limits) === sentence)
  );

  return [
    ...denies.map((deny) => denyRow(deny, catalog)),
    ...groups.map((group) => limitRow(group, catalog)),
  ];
}
