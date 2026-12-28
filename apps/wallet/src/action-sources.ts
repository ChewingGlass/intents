import type { Offered } from "@intents/command/model/offered";

export const ACTION_SOURCES_ID = "action-sources";

export const ACTION_SOURCES_HASH = `#${ACTION_SOURCES_ID}`;

/// The sources that publish actions and that the person has not turned on.
export function sourcesOff(offered: Offered): string[] {
  const { organizations, chosen = organizations } = offered;

  return organizations.filter((name) => !chosen.includes(name));
}
