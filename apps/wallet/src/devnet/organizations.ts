// The registry organizations whose definitions the command bar offers, in the order that the person
// ranks them. Two organizations can publish the same verb, and the higher-ranked one's reading wins
// when both fill a command equally. The choice lives in this browser, for each owner.

import { z } from "zod";

/// chewing.glass publishes the actions.
export const DEFAULT_ORGANIZATIONS: readonly string[] = ["chewing.glass"];

const keyOf = (owner: string) => `intents:organizations:${owner}`;
const Saved = z.array(z.string());

function read(key: string): readonly string[] | null {
  const parsed = Saved.safeParse(JSON.parse(localStorage.getItem(key) ?? "null"));
  return parsed.success ? parsed.data : null;
}

/// The owner's ranked organizations, or the defaults.
export function savedOrganizations(owner: string): readonly string[] {
  try {
    return read(keyOf(owner)) ?? DEFAULT_ORGANIZATIONS;
  } catch {
    return DEFAULT_ORGANIZATIONS;
  }
}

export function saveOrganizations(owner: string, organizations: readonly string[]): void {
  try {
    localStorage.setItem(keyOf(owner), JSON.stringify(organizations));
  } catch {
    // The choice then lasts for this page load only.
  }
}

/// The organization that publishes a document, from its id such as `chewing.glass/token.transfer`.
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
