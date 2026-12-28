// The inputs that a read fills and that the command leaves empty, while the read has not answered.
// A read that failed has answered, so its input is not pending: the problem lines state the failure.

import type { CommandContext } from "#/context";
import { lookupFor, lookupReads } from "#/lookups";
import { roleOf } from "#/model/inputs";
import type { Parsed } from "#/parse";
import { quotedTransaction, quoteFor, quoteKey } from "#/quotes";
import { lookupsWanted } from "./lookup-reads";
import { quotedInputs, quotesWanted } from "./quote-reads";

/// `key` is the chip key of the input, `label` the words that name it, such as "min out", and `note`
/// says what the wait is for.
export interface PendingInput {
  key: string;
  label: string;
  note: string;
}

function lookupsLoading(parsed: Parsed, context: CommandContext): boolean {
  const { action, values, acting } = parsed;
  if (action === null || lookupReads(action).length === 0 || !lookupsWanted(parsed, context))
    return false;

  return lookupFor({ context, action, values, acting }).kind === "loading";
}

function pendingLookups(parsed: Parsed): PendingInput[] {
  const { action, values } = parsed;
  if (action === null) return [];

  return action.phrase.options.flatMap((option) => {
    const { key } = option.slot;
    const input = action.definition.inputs.find((entry) => entry.name === key);
    const filled = (values[key] ?? "") !== "";

    return input !== undefined && roleOf(input).kind === "lookup" && !filled
      ? [{ key, label: option.words.join(" "), note: "looking it up…" }]
      : [];
  });
}

/// A quote waits for the lookups that it needs, so it is pending while they are.
function pendingQuotes(
  parsed: Parsed,
  context: CommandContext,
  lookupsPending: boolean
): PendingInput[] {
  const transaction = quotedTransaction(parsed);
  const { action, values, acting } = transaction;
  if (action === null || !(lookupsPending || quotesWanted(parsed, context))) return [];

  const command = quoteKey(action, values, acting);
  const prefix = parsed.nested === null ? "" : `${parsed.nested.key}/`;

  return quotedInputs(transaction).flatMap(({ option }) => {
    const { key } = option.slot;
    const state = quoteFor(context.quotes, key, command);
    const answered = state !== undefined && state.kind !== "outdated";

    return answered || (values[key] ?? "") !== ""
      ? []
      : [{ key: `${prefix}${key}`, label: option.words.join(" "), note: "getting a quote…" }];
  });
}

export function pendingInputs(parsed: Parsed, context: CommandContext): PendingInput[] {
  const loading = lookupsLoading(parsed, context);

  return [...(loading ? pendingLookups(parsed) : []), ...pendingQuotes(parsed, context, loading)];
}
