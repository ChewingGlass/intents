// The scope that the owner chose for a new bunker, kept until the bunker runs under it. The bunker
// can land while the text that applies the choice does not. The next connect then finds the bunker
// and applies the choice, instead of leaving the bunker under the default entries.

import { z } from "zod";

const NewWalletScope = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("default") }),
  z.object({ kind: z.literal("custom"), entries: z.array(z.string()).readonly() }),
  z.object({ kind: z.literal("existing"), address: z.string() }),
]);
export type NewWalletScope = z.infer<typeof NewWalletScope>;

const choiceKey = (owner: string) => `intents:vector-scope-choice:${owner}`;

export function rememberScopeChoice(owner: string, choice: NewWalletScope): void {
  try {
    localStorage.setItem(choiceKey(owner), JSON.stringify(choice));
  } catch {
    // Without storage a retry keeps the default entries.
  }
}

export function forgetScopeChoice(owner: string): void {
  try {
    localStorage.removeItem(choiceKey(owner));
  } catch {
    // Without storage nothing was kept.
  }
}

/// The choice that has not applied yet, or `null`.
export function pendingScopeChoice(owner: string): NewWalletScope | null {
  try {
    const kept = NewWalletScope.safeParse(JSON.parse(localStorage.getItem(choiceKey(owner)) ?? ""));

    return kept.success ? kept.data : null;
  } catch {
    return null;
  }
}
