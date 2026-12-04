// The accounts that this page created for a vault, such as a collectible's asset, kept in this
// browser. A Core asset has no address that the page can derive, so the page reads the ones it
// made with the vault's other accounts. One that someone else sends the vault does not show.

const MAX_KEPT = 64;

const key = (vault: string) => `created:${vault}`;

export function createdAccounts(vault: string): string[] {
  try {
    const kept: unknown = JSON.parse(localStorage.getItem(key(vault)) ?? "[]");
    return Array.isArray(kept)
      ? kept.filter((entry): entry is string => typeof entry === "string")
      : [];
  } catch {
    return [];
  }
}

export function rememberCreated(vault: string, addresses: string[]): void {
  if (addresses.length === 0) return;

  const kept = [...new Set([...addresses, ...createdAccounts(vault)])].slice(0, MAX_KEPT);
  try {
    localStorage.setItem(key(vault), JSON.stringify(kept));
  } catch {
    // A browser that blocks storage shows this session's collectibles only until a reload.
  }
}
