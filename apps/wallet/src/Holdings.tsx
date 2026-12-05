import { TokenMark } from "./TokenMark";
import { formatAmount, type Holding, holdingChanges } from "./tokens";

/// The vault's tokens. `before` is what it held before the last landing, so each row shows how its
/// balance changed.
export function Holdings(props: {
  holdings: Holding[];
  before?: Holding[] | null;
  title?: string;
}) {
  const title = props.title ?? "Holdings";
  const changes = props.before == null ? [] : holdingChanges(props.before, props.holdings);
  const delta = (mint: string) => {
    const change = changes.find((entry) => entry.mint === mint);
    if (change === undefined) return "";

    const moved = change.after - change.before;
    return `${moved > 0 ? "+" : "−"}${formatAmount(Math.abs(moved))}`;
  };

  return (
    <>
      <h2 className="bk-heading mb-2">{title}</h2>
      {props.holdings.length === 0 ? (
        <p className="text-[14px] text-bk-subtle">
          Empty. Send tokens to the vault address to fund it.
        </p>
      ) : (
        <ul aria-label={title} className="flex flex-col">
          {props.holdings.map((holding) => (
            <li key={holding.mint} className="flex min-h-[52px] items-center gap-3">
              <TokenMark token={holding} />
              <div className="flex min-w-0 flex-1 flex-col">
                <span className="truncate font-medium">{holding.name}</span>
                <span className="truncate text-[13px] text-bk-subtle">{holding.symbol}</span>
              </div>
              <div className="flex flex-col items-end">
                <span className="font-medium tabular-nums">{formatAmount(holding.amount)}</span>
                <span className="text-[13px] text-bk-brand tabular-nums">
                  {delta(holding.mint)}
                </span>
              </div>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
