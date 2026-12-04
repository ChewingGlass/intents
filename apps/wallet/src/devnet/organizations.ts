// The registry organizations whose interfaces the page offers. Two organizations can publish the
// same verb, so the person picks which ones to trust. The choice lives in this browser.

import { z } from "zod";

export const DEFAULT_ORGANIZATIONS: readonly string[] = ["chewing.glass"];

const KEY = "bunker:organizations";
const Saved = z.array(z.string());

export function savedOrganizations(): readonly string[] {
  try {
    const parsed = Saved.safeParse(JSON.parse(localStorage.getItem(KEY) ?? "null"));
    return parsed.success ? parsed.data : DEFAULT_ORGANIZATIONS;
  } catch {
    return DEFAULT_ORGANIZATIONS;
  }
}

export function saveOrganizations(organizations: readonly string[]): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(organizations));
  } catch {
    // The choice then lasts for this page load only.
  }
}

/// The organization that publishes a document, from its id such as `chewing.glass/token.transfer`.
export function organizationOf(id: string): string {
  return id.split("/")[0] ?? "";
}
