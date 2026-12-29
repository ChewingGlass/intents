// "Who it can pay" in plain words. An action shows by the words of its title before the first
// value, such as "Send" for "Send … to …".

import type { CatalogAction } from "@/model/publisher-catalog";
import type { ReachRow } from "@/model/send-limits";

const shortTitle = (action: CatalogAction) => action.title.split("…")[0]?.trim() || action.family;

const listed = (rows: readonly ReachRow[]) =>
  new Intl.ListFormat("en", { type: "conjunction" }).format([
    ...new Set(rows.map((row) => shortTitle(row.action))),
  ]);

const labeledSentence = (labeled: number) =>
  labeled === 0
    ? "Only your labeled addresses (0). You have none yet, so this bunker cannot send."
    : `Only your labeled addresses (${labeled}).`;

/// Who `rows` can pay. When some actions can pay wider, the sentence names the actions whose
/// entries limit their recipients.
export function reachSentence(rows: readonly ReachRow[], labeled: number): string {
  const anyone = rows.some((row) => row.reach === "anyone");
  const toLabeled = rows.filter((row) => row.reach === "labeled");
  const limited = rows.filter((row) => row.reach === "limited");
  if (!anyone && limited.length === 0)
    return toLabeled.length === 0 ? "Nobody. This bunker cannot send." : labeledSentence(labeled);

  return [
    anyone ? "Anyone." : "Only some addresses.",
    ...(toLabeled.length === 0
      ? []
      : [`With ${listed(toLabeled)}, it pays only your labeled addresses.`]),
    ...(limited.length === 0
      ? []
      : [`With ${listed(limited)}, it pays only the addresses that its limits allow.`]),
  ].join(" ");
}
