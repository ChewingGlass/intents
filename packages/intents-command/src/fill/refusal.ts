// Why no implementation applies, from the messages of the `applies` checks that failed. The line
// goes to the input that the person typed last when a refusal names it, so a deposit into the wrong
// vault speaks about the vault. Else it goes to the input that the most refusals name. Only the
// implementations that the service marks as closest count, so no unrelated one gives the reason.

import type { Candidate } from "@intents/client/service";

import { type Action, implementationName } from "#/model/actions";

export interface Refusal {
  input: string;
  message: string;
}

interface Stated {
  name: string;
  input: string;
  message: string;
}

function statedOf(action: Action, candidates: Candidate[]): Stated[] {
  return candidates.flatMap((candidate) => {
    const { input, message } = candidate.failed ?? {};
    if (!candidate.approved || candidate.closest === false || input == null || message == null)
      return [];

    return [{ name: implementationName(candidate.id, action.id), input, message }];
  });
}

function mostNamed(stated: Stated[]): string | undefined {
  const counts = new Map<string, number>();
  for (const one of stated) counts.set(one.input, (counts.get(one.input) ?? 0) + 1);

  return [...counts].reduce<[string, number] | undefined>(
    (best, entry) => (best === undefined || entry[1] > best[1] ? entry : best),
    undefined
  )?.[0];
}

/// `typedLast` is the input that the person typed last, or null.
export function refusalOf(
  action: Action,
  candidates: Candidate[],
  typedLast: string | null
): Refusal | null {
  const stated = statedOf(action, candidates);
  const input = stated.some((one) => one.input === typedLast) ? typedLast : mostNamed(stated);
  if (input === null || input === undefined) return null;

  const about = stated.filter((one) => one.input === input);
  const messages = [...new Set(about.map((one) => one.message))];
  const [only] = messages;
  if (only !== undefined && messages.length === 1) return { input, message: only };

  const lines = about.map((one) => `${one.name}: ${one.message}`);
  return { input, message: ["No implementation takes this value.", ...lines].join("\n") };
}
