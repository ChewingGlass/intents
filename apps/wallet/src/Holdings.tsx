import { balanceText, type Holding, heldText } from "@intents/command/model/holdings";
import { Address } from "@solana/ui/address";
import { Change } from "@solana/ui/change";
import { List } from "@solana/ui/list";

import { shownName } from "./names";
import { RowActions, type RowCommands } from "./RowActions";
import { TokenMark } from "./TokenMark";
import { type HoldingChange, holdingChanges, SOL_MINT } from "./tokens";

const delta = (change: HoldingChange) => change.after - change.before;

const deltaText = (change: HoldingChange) =>
  `${delta(change) > 0n ? "+" : "−"}${balanceText(delta(change) < 0n ? -delta(change) : delta(change), change.decimals)}`;

/// The vault's tokens. `before` is what it held before the last landing, so each row shows how its
/// balance changed.
export function Holdings(props: {
  holdings: Holding[];
  before?: Holding[] | null;
  title?: string;
  /** The row menus that start a command for a token. A page without a bar has none. */
  commands?: RowCommands;
}) {
  const { commands } = props;
  const title = props.title ?? "Holdings";
  const changes = props.before == null ? [] : holdingChanges(props.before, props.holdings);
  const moved = (mint: string) => {
    const change = changes.find((entry) => entry.mint === mint);
    return change === undefined ? null : change;
  };

  return (
    <section className="flex flex-col gap-xs" aria-label={title}>
      <h2 className="type-heading-xs text-strong">{title}</h2>
      {props.holdings.length === 0 ? (
        <p className="type-body-sm text-subtle">
          Empty. Send tokens to this bunker's address to fund it.
        </p>
      ) : (
        <List.Root aria-label={title}>
          {props.holdings.map((holding) => {
            const change = moved(holding.mint);
            return (
              <List.Item key={holding.mint}>
                <List.Media>
                  <TokenMark token={holding} size="md" />
                </List.Media>
                <List.Content>
                  <List.Title>{holding.name}</List.Title>
                  <List.Description>
                    {holding.symbol}
                    {holding.mint !== SOL_MINT && (
                      <>
                        {" · "}
                        <Address value={holding.mint} size="xs" />
                      </>
                    )}
                  </List.Description>
                </List.Content>
                <List.End>
                  <List.Value>{heldText(holding)}</List.Value>
                  {change !== null && (
                    <Change value={Number(delta(change))} size="xs" icon="none">
                      {deltaText(change)}
                    </Change>
                  )}
                </List.End>
                {commands !== undefined && (
                  <List.Actions>
                    <RowActions
                      row={{
                        kind: "token",
                        address: holding.mint,
                        name: holding.symbol === holding.mint ? null : holding.symbol,
                        bookKind: "mint",
                      }}
                      commands={commands}
                      hintLabel={
                        shownName(holding.mint, commands.context.wallet, props.holdings).kind ===
                        "unnamed"
                      }
                      nameable={holding.mint !== SOL_MINT}
                    />
                  </List.Actions>
                )}
              </List.Item>
            );
          })}
        </List.Root>
      )}
    </section>
  );
}
