// A token as the page shows it: a held token's name and image, else a chosen organization's label,
// else its short address. The names are suggestions of the page. A signed text prints its own.

import { short } from "@intents/command/model/addresses";
import { formatAmount, type Holding, unitsText } from "@intents/command/model/holdings";
import { labelsOfKind } from "@intents/command/model/offered";
import { Avatar } from "@solana/ui/avatar";
import { List } from "@solana/ui/list";

import type { WalletState } from "@/data";
import { useTokenImage } from "@/devnet/token-image";
import type { ShownName } from "@/names";
import { SOL, SOL_MINT } from "@/tokens";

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
  if (name.kind === "native" || name.kind === "book") return name.label;

  return (
    <>
      {name.label} <span className="type-body-xs text-subtle">({name.short})</span>
    </>
  );
}

const COLORS = ["emerald", "sky", "teal", "cyan", "pink", "indigo"] as const;

/// A fallback color that stays the same for a mint.
function mintColor(mint: string): (typeof COLORS)[number] {
  const sum = [...mint].reduce((total, character) => total + character.charCodeAt(0), 0);
  return COLORS[sum % COLORS.length] ?? "indigo";
}

/// The token's image, or its first letters until the image loads or when it has none. Without a
/// size, the avatar takes the size of the list row that holds it.
export function TokenMark(props: {
  token: Pick<ShownToken, "mint" | "symbol" | "uri" | "image">;
  size?: "xs" | "sm" | "md";
}) {
  const image = useTokenImage(props.token);

  return (
    <Avatar.Root size={props.size} color={mintColor(props.token.mint)} aria-hidden>
      {image !== null && <Avatar.Image src={image} alt="" referrerPolicy="no-referrer" />}
      <Avatar.Fallback>{props.token.symbol.slice(0, 2)}</Avatar.Fallback>
    </Avatar.Root>
  );
}

/// The token's image as the media of a list row. A token without an image gives no media, so its
/// row is text only.
export function TokenLogoMedia(props: {
  token: Pick<ShownToken, "mint" | "uri" | "image">;
  size?: "xs" | "sm" | "md";
}) {
  const image = useTokenImage(props.token);
  if (image === null) return null;

  return (
    <List.Media>
      <Avatar.Root size={props.size} color={mintColor(props.token.mint)} aria-hidden>
        <Avatar.Image src={image} alt="" referrerPolicy="no-referrer" />
      </Avatar.Root>
    </List.Media>
  );
}
