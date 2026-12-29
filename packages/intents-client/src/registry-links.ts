// The hash routes of the registry site that another app links to. The site and the wallet build each
// link here, so both use one format.

export type DocumentKind = "interface" | "implementation";

/// Two versions of one document. Without versions, the page compares the previous version with the
/// head.
export interface DiffRoute {
  kind: DocumentKind;
  id: string;
  versions: { from: string; to: string } | null;
}

const DIFF = "#diff=";
const VERSION = /^\d+\.\d+\.\d+$/;

/// `#diff=implementation/solana.org%2Fintents.scope.widen/1.3.0...1.4.0`.
export function diffHash(route: DiffRoute): string {
  const versions = route.versions === null ? "" : `/${route.versions.from}...${route.versions.to}`;

  return `${DIFF}${route.kind}/${encodeURIComponent(route.id)}${versions}`;
}

/// The diff that `hash` names, or `null` for any other hash.
export function diffOfHash(hash: string): DiffRoute | null {
  if (!hash.startsWith(DIFF)) return null;

  const [kind, encoded, range, ...rest] = hash.slice(DIFF.length).split("/");
  if ((kind !== "interface" && kind !== "implementation") || encoded === undefined) return null;
  if (rest.length > 0) return null;

  const id = decoded(encoded);
  if (id === null || id === "") return null;
  if (range === undefined) return { kind, id, versions: null };

  const [from, to, ...more] = range.split("...");
  const valid = from !== undefined && to !== undefined && more.length === 0;

  return valid && VERSION.test(from) && VERSION.test(to)
    ? { kind, id, versions: { from, to } }
    : null;
}

function decoded(text: string): string | null {
  try {
    return decodeURIComponent(text);
  } catch {
    return null;
  }
}
