// The entries that a new wallet's own scope starts from. The edit plan for a custom list comes from
// `@sdp/intents-client/own-scope`.

import { checkOwnScopeEntries } from "@sdp/intents-client/own-scope";

/// The default entries of the devnet registry. The scope that the service creates holds these.
export const DEFAULT_ENTRIES: readonly string[] = ["org:solana.org", "org:chewing.glass"];

/// Why the registry or the owner could not use `entries`, or `null` when they are usable.
export function entryRefusal(entries: readonly string[]): string | null {
  try {
    checkOwnScopeEntries(entries);

    return null;
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
}
