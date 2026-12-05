import { tokenAmount } from "@/known";
import { nameOf } from "@/names";
import { useListEntries, useMintFacts } from "@/queries";

/// An amount in base units, in its mint's units and with the label that a list gives the mint.
export function TokenAmount({ mint, amount }: { mint: string; amount: string }) {
  const entries = useListEntries();
  const decimals = useMintFacts([mint]).get(mint)?.decimals;

  return <>{tokenAmount(amount, mint, nameOf(mint, [], entries), decimals)}</>;
}
