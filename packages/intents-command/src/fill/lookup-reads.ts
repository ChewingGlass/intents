// The lookup reads of a command, which find each input that the person could pick and leaves out,
// such as a withdrawal's asset, and what the person holds of the vault. The reads go in one batch.
// Any failure fails every lookup, so it shows on each input that a lookup fills.

import type { CommandContext } from "#/context";
import { type Lookups, lookupBoundInputs, lookupKey, lookupReads, NO_LOOKUPS } from "#/lookups";
import type { Parsed } from "#/parse";
import { checked } from "#/problems";
import { NO_QUOTES } from "#/quotes";
import { lookedUpCommand } from "./prepare";
import type { CommandService } from "./service";

/// Whether the wallet reads the lookups: each input that they bind holds a value without a problem.
export function lookupsWanted(parsed: Parsed, context: CommandContext): boolean {
  const { action } = parsed;
  if (action === null || parsed.nested !== null || lookupReads(action).length === 0) return false;

  const found = checked(parsed, { ...context, lookups: NO_LOOKUPS, quotes: NO_QUOTES });
  const bound = new Set(lookupBoundInputs(action));
  return ![...found.missing, ...Object.keys(found.problems)].some((key) => bound.has(key));
}

export async function lookupsOf(
  parsed: Parsed,
  context: CommandContext,
  service: CommandService,
  feePayer: string
): Promise<Lookups> {
  const command = lookupKey(parsed.action, parsed.values, parsed.acting.address);

  try {
    const outputs = await lookedUpCommand(parsed, context, service, feePayer);
    return { command, state: { kind: "found", outputs } };
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    return { command, state: { kind: "failed", message } };
  }
}
