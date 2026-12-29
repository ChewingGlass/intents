// The entries of a scope as the classification and the scope page read them: each limit named by
// its interface, and each stored restriction with the hash that names it in a removal.

import { base58 } from "@intents/client/encoding";

import { hash } from "@/devnet/bytes";
import type { ScopeView } from "@/devnet/scope";
import { readEntryLimits } from "@/devnet/scope-limits";
import type { HeldScope } from "@/model/send-limits";

/// The entries of `scope` with their limits read from their interfaces, and the hash of each stored
/// restriction.
export async function readHeldScope(
  scope: Pick<ScopeView, "rules" | "restrictions">
): Promise<HeldScope> {
  const allows = scope.rules.map(async ({ rule, limits }) => ({
    rule,
    limits: await readEntryLimits(rule, limits),
  }));
  const restrictions = scope.restrictions.map(async ({ rule, limits, entry }) => ({
    rule,
    limits: await readEntryLimits(rule, limits),
    hash: base58(await hash(entry)),
  }));

  return { allows: await Promise.all(allows), restrictions: await Promise.all(restrictions) };
}
