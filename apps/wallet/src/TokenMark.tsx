// A token as the page shows it: a held token's name and image, else a chosen organization's label,
// else its short address. The names are suggestions of the page. A signed text prints its own.

import { short } from "@/addresses";
import type { WalletState } from "@/data";
import { useTokenImage } from "@/devnet/token-image";
import { labelsOfKind } from "@/model/offered";
import type { ShownName } from "@/names";
import { formatAmount, type Holding, SOL, SOL_MINT, unitsText } from "@/tokens";

export interface ShownToken {
  mint: string;
  symbol: string;
  /** Null when neither a holding nor a read gave the mint's decimals. */
  decimals: number | null;
  uri?: string;
  image?: string;
}

/// `holdings` go first, so a multisig's command names its own tokens. `decimals` are those that the
/// command's reads reported.
export function shownToken(
  mint: string,
  wallet: WalletState,
  holdings: readonly Holding[],
  decimals: ReadonlyMap<string, number> = new Map()
): ShownToken {
  if (mint === SOL_MINT) return SOL;

  const held = [...holdings, ...wallet.holdings].find((holding) => holding.mint === mint);
  if (held !== undefined) return held;

  const listed =
    wallet.offered === null ? undefined : labelsOfKind(wallet.offered, "mint").get(mint);
  return { mint, symbol: listed ?? short(mint), decimals: decimals.get(mint) ?? null };
}

/// An amount in base units as it goes before the token's name. Without decimals it counts base units.
export function unitsQuantity(units: bigint, decimals: number | null): string {
  return decimals === null
    ? `${units} base units of`
    : formatAmount(Number(unitsText(units, decimals)), decimals);
}

/// A name, with the short address of a suggested one in a quieter tone.
export function Named(props: { name: ShownName }) {
  const { name } = props;
  if (name.kind === "unnamed") return name.short;
  if (name.kind === "own") return name.label;

  return (
    <>
      {name.label} <span className="text-[0.7em] font-medium text-bk-subtle">({name.short})</span>
    </>
  );
}

const SIZES = {
  sm: "size-[26px] text-[9px]",
  md: "size-9 text-[11px]",
} as const;

/// The token's image, or its first letters on a tint until the image loads or when it has none.
export function TokenMark(props: {
  token: Pick<ShownToken, "symbol" | "uri" | "image">;
  size?: keyof typeof SIZES;
}) {
  const image = useTokenImage(props.token);
  const size = SIZES[props.size ?? "md"];

  return (
    <span
      aria-hidden
      className={`flex shrink-0 items-center justify-center overflow-hidden rounded-full bg-bk-brand-tint font-bold text-bk-brand-strong ${size}`}
    >
      {image === null ? (
        props.token.symbol.slice(0, 3).toUpperCase()
      ) : (
        <img src={image} alt="" referrerPolicy="no-referrer" className="size-full object-cover" />
      )}
    </span>
  );
}
