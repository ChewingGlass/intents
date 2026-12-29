// The limits of a scope entry in plain words, such as "Only to your labeled addresses" or "Amount
// at most 500". An address in the text stays an address, and the page names it.

import { words } from "@intents/command/model/inputs";

import type { ReadLimit } from "@/devnet/scope-limits";

/// The words of each operator, in the order of the registry's `ScopeOp`.
const OPERATOR_WORDS = ["is", "below", "at most", "above", "at least"] as const;
const IN_LABEL_BOOK = 5;
const RECIPIENT = "to";

const capitalized = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

export function limitWords({ name, operator, value }: ReadLimit): string {
  if (operator === IN_LABEL_BOOK)
    return name === RECIPIENT
      ? "Only to your labeled addresses"
      : `Only when the ${words(name)} is one of your labeled addresses`;

  const verb = OPERATOR_WORDS[operator] ?? "is limited to";

  return `${capitalized(words(name))} ${verb} ${value ?? ""}`.trim();
}

/// The limits of one entry as one sentence, such as "Only to your labeled addresses. Amount at most
/// 5."
export const limitsSentence = (limits: readonly ReadLimit[]): string =>
  limits.map((limit) => `${limitWords(limit)}.`).join(" ");
