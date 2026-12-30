// A label book holds at most `MAX_LABELS` labels. The wallet refuses a text that adds past it before
// the owner signs, because the registry refuses the add.

import type { IntentRequest } from "@intents/command/fill/prepare";

/// `MAX_LABELS` of the spec crate: the most labels that the registry lets a book hold.
export const MAX_LABELS = 4096;
export const BOOK_FULL = "This bunker has the most labels it can hold. Remove one first.";

const labelsAction = (intent: IntentRequest): string | null =>
  intent.interface.match(/^solana\.org\/(labels\.(?:add|remove))@/)?.[1] ?? null;

const addresses = (intent: IntentRequest): string[] => {
  const value = intent.inputs.addresses;
  return Array.isArray(value) ? value.filter((entry) => typeof entry === "string") : [];
};

/// Whether `intents` add a label to the book of `vault`.
export function addsLabels(intents: readonly IntentRequest[], vault: string): boolean {
  return intents.some(
    (intent) => labelsAction(intent) === "labels.add" && intent.inputs.owner === vault
  );
}

/// How many labels the book of `vault` holds after `intents`, from the addresses that it holds now.
/// An add of a held address changes its label and holds no more.
export function labelsAfter(
  held: readonly string[],
  intents: readonly IntentRequest[],
  vault: string
): number {
  const after = new Set(held);
  for (const intent of intents.filter((intent) => intent.inputs.owner === vault)) {
    const action = labelsAction(intent);
    for (const address of addresses(intent)) {
      if (action === "labels.add") after.add(address);
      if (action === "labels.remove") after.delete(address);
    }
  }

  return after.size;
}
