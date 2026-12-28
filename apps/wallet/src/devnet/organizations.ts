// The registry organizations whose definitions the command bar offers, in the order that the person
// ranks them. Two organizations can publish the same verb, and the higher-ranked one's reading wins
// when both fill a command equally. The choice lives in this browser, for each owner.

import { persisted } from "@intents/client/persisted";
import { z } from "zod";

/// solana.org publishes the core actions, and chewing.glass the actions of protocols.
export const DEFAULT_ORGANIZATIONS: readonly string[] = ["solana.org", "chewing.glass"];

/// The core actions moved from chewing.glass to this organization, so a list saved before the move
/// takes it at the end.
const CORE_ORGANIZATION = "solana.org";

const saved = (owner: string) => persisted(`intents:organizations:${owner}`, z.array(z.string()));

/// The owner's ranked organizations with the core organization, or the defaults.
export function savedOrganizations(owner: string): readonly string[] {
  const chosen = saved(owner).read();
  if (chosen === null) return DEFAULT_ORGANIZATIONS;

  return chosen.includes(CORE_ORGANIZATION) ? chosen : [...chosen, CORE_ORGANIZATION];
}

export const saveOrganizations = (owner: string, organizations: readonly string[]): void =>
  saved(owner).write([...organizations]);

/// The organization that publishes a document, from its id such as `solana.org/token.transfer`.
export function organizationOf(id: string): string {
  return id.split("/")[0] ?? "";
}

/// `organizations` with `name` moved one place up (`step` -1) or down (`step` 1).
export function moved(organizations: readonly string[], name: string, step: -1 | 1): string[] {
  const at = organizations.indexOf(name);
  const to = at + step;
  if (at === -1 || to < 0 || to >= organizations.length) return [...organizations];

  const next = [...organizations];
  const other = next[to];
  if (other === undefined) return next;

  next[to] = name;
  next[at] = other;
  return next;
}
