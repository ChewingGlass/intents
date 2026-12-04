import { Avatar } from "@solana/ui/avatar";
import { List } from "@solana/ui/list";
import type { ReactNode } from "react";
import { formatAmount, type Holding } from "./tokens";

/// The vault's tokens. `actions` adds buttons to a row, such as Buy and Sell for a Pump.fun coin.
export function Holdings(props: {
  holdings: Holding[];
  title?: string;
  actions?: (holding: Holding) => ReactNode;
}) {
  const title = props.title ?? "Holdings";

  return (
    <section className="flex flex-col gap-xs" aria-label={title}>
      <h2 className="type-heading-xs text-strong">{title}</h2>
      {props.holdings.length === 0 ? (
        <p className="type-body-sm text-subtle">
          Empty. Send tokens to the vault address to fund it.
        </p>
      ) : (
        <List.Root aria-label={title}>
          {props.holdings.map((holding) => {
            const actions = props.actions?.(holding);
            return (
              <List.Item key={holding.symbol}>
                <List.Media>
                  <Avatar.Root size="md" color={holding.color}>
                    <Avatar.Fallback>{holding.symbol.slice(0, 2)}</Avatar.Fallback>
                  </Avatar.Root>
                </List.Media>
                <List.Content>
                  <List.Title>{holding.name}</List.Title>
                  <List.Description>{holding.symbol}</List.Description>
                </List.Content>
                <List.End>
                  <List.Value>{formatAmount(holding.amount)}</List.Value>
                </List.End>
                {actions && <List.Actions>{actions}</List.Actions>}
              </List.Item>
            );
          })}
        </List.Root>
      )}
    </section>
  );
}
