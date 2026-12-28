// The page's hash routes. `#vectors` opens the Vector wallets page, and `#interface=<id>` opens the
// registry on one interface, so a link can name it.

const INTERFACE = "#interface=";

export function interfaceHash(id: string): string {
  return `${INTERFACE}${encodeURIComponent(id)}`;
}

/// The interface id that `hash` names, or `null` for any other hash.
export function interfaceOfHash(hash: string): string | null {
  if (!hash.startsWith(INTERFACE)) return null;

  const id = decodeURIComponent(hash.slice(INTERFACE.length));

  return id === "" ? null : id;
}
