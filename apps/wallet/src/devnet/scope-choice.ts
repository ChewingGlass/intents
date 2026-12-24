// The scope that the owner chose for a new bunker, kept until the bunker runs under it. The bunker
// can land while the text that applies the choice does not. The next connect then finds the bunker
// and applies the choice, instead of leaving the bunker under the default entries.

import { persisted } from "@intents/client/persisted";
import { z } from "zod";

const NewWalletScope = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("default") }),
  z.object({ kind: z.literal("custom"), entries: z.array(z.string()).readonly() }),
  z.object({ kind: z.literal("existing"), address: z.string() }),
]);
export type NewWalletScope = z.infer<typeof NewWalletScope>;

const choice = (owner: string) => persisted(`intents:vector-scope-choice:${owner}`, NewWalletScope);

export const rememberScopeChoice = (owner: string, chosen: NewWalletScope): void =>
  choice(owner).write(chosen);

export const forgetScopeChoice = (owner: string): void => choice(owner).remove();

/// The choice that has not applied yet, or `null`.
export const pendingScopeChoice = (owner: string): NewWalletScope | null => choice(owner).read();
