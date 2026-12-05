// An address as the page names it outside a signed text. A suggested name carries the short address,
// because anyone can give a token or a list entry any name.

import { isAddress, short } from "@/addresses";
import type { WalletState } from "@/data";
import { type Holding, SOL_MINT } from "@/tokens";

export type ShownName =
  | { kind: "own"; label: string }
  | { kind: "suggested"; label: string; short: string }
  | { kind: "unnamed"; short: string };

type Naming = Pick<WalletState, "book" | "multisigs" | "offered" | "holdings">;

const SOL_NAME: ShownName = { kind: "own", label: "SOL" };

/// A token's symbol is its whole mint when nothing names it (`devnet/token-names.ts`).
function suggestedName(address: string, wallet: Naming, holdings: readonly Holding[]) {
  const held = [...holdings, ...wallet.holdings].find((holding) => holding.mint === address);
  if (held !== undefined && held.symbol !== address) return held.symbol;

  return [...(wallet.offered?.lists.values() ?? [])]
    .flat()
    .find((entry) => entry.address === address)?.label;
}

/// `holdings` go first, so a multisig's command names its own tokens. The spec names native SOL in
/// every text, so SOL stands alone.
export function shownName(
  address: string,
  wallet: Naming,
  holdings: readonly Holding[] = []
): ShownName {
  if (address === SOL_MINT) return SOL_NAME;

  const own = [...wallet.book, ...wallet.multisigs].find((entry) => entry.address === address);
  if (own !== undefined) return { kind: "own", label: own.name };

  const suggested = suggestedName(address, wallet, holdings);
  return suggested === undefined
    ? { kind: "unnamed", short: short(address) }
    : { kind: "suggested", label: suggested, short: short(address) };
}

export function nameText(name: ShownName): string {
  switch (name.kind) {
    case "own":
      return name.label;
    case "suggested":
      return `${name.label} (${name.short})`;
    case "unnamed":
      return name.short;
  }
}

/// A whole address, or a short one as `short` and the service's displays write it, that no other
/// base58 letter touches.
const ADDRESS_RUN =
  /(?<![1-9A-HJ-NP-Za-km-z])(?:[1-9A-HJ-NP-Za-km-z]{32,44}|[1-9A-HJ-NP-Za-km-z]{4}…[1-9A-HJ-NP-Za-km-z]{4})(?![1-9A-HJ-NP-Za-km-z])/g;

/// The address that a run writes: itself when it decodes to 32 bytes, or the one address of
/// `printed` whose short form it is.
function addressOf(run: string, printed: readonly string[]): string | undefined {
  if (isAddress(run)) return run;

  const matches = [...new Set(printed.filter((address) => short(address) === run))];
  return matches.length === 1 ? matches[0] : undefined;
}

/// The text with each address in it named, such as a guarantee or a display, which name only what
/// the signer's own book labels. A display writes an address short, so `printed` lists the intent's
/// own addresses, and a short run that none of them writes stays as it is.
export function namedText(
  text: string,
  wallet: Naming,
  holdings: readonly Holding[] = [],
  printed: readonly string[] = []
): string {
  return text.replace(ADDRESS_RUN, (run) => {
    const address = addressOf(run, printed);
    return address === undefined ? run : nameText(shownName(address, wallet, holdings));
  });
}

/// The addresses among an intent's inputs, alone or in a list.
export function inputAddresses(inputs: Readonly<Record<string, unknown>>): string[] {
  return Object.values(inputs)
    .flatMap((value) => (Array.isArray(value) ? value : [value]))
    .filter((value): value is string => typeof value === "string" && isAddress(value));
}
