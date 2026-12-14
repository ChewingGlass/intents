import { withoutVersion } from "@sdp/intents-command/model/offered";

import type { HistoryEntry } from "@/devnet/history";

/// The interfaces of the vault's landed intents, the most recent first, each once.
export function recentInterfaces(entries: readonly HistoryEntry[]): string[] {
  const ids = entries.flatMap((entry) =>
    entry.kind === "intents"
      ? entry.intents.flatMap((intent) =>
          intent.interface === undefined ? [] : [withoutVersion(intent.interface)]
        )
      : []
  );

  return [...new Set(ids)];
}
