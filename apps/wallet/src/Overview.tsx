import { RiImageLine, RiStackLine } from "@remixicon/react";
import { Avatar } from "@solana/ui/avatar";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { List } from "@solana/ui/list";
import { short } from "./addresses";

import type { Completion } from "./completions";
import { type ActionId, actionOf, type WalletState } from "./data";
import { earnValue, reserveFor, type StakePosition, type StakeStatus } from "./positions";
import { PROVIDERS } from "./providers";
import { balance, LIQUID_RATE } from "./tokens";

const STATUS: Record<StakeStatus, { label: string; tone: "success" | "info" | "warning" }> = {
  activating: { label: "Activating", tone: "info" },
  active: { label: "Earning", tone: "success" },
  deactivating: { label: "Unstaking", tone: "warning" },
};

function format(value: number): string {
  return value.toLocaleString("en-US", { maximumFractionDigits: Math.abs(value) >= 1000 ? 0 : 2 });
}

/// The three balances a person checks first: what they can spend, what is staked, what is earning.
export function BalanceCards({ wallet }: { wallet: WalletState }) {
  const native = wallet.stakes.filter((s) => s.status !== "deactivating");
  const liquid = (["mSOL", "JitoSOL"] as const).filter(
    (symbol) => balance(wallet.holdings, symbol) > 0
  );
  const staked =
    native.reduce((total, s) => total + s.amount, 0) +
    liquid.reduce(
      (total, symbol) => total + balance(wallet.holdings, symbol) * LIQUID_RATE[symbol],
      0
    );
  const stakedWith = [...native.map((s) => s.validator), ...liquid];
  const earning = wallet.earn.map((p) => `${format(earnValue(p))} ${p.asset}`);

  return (
    <section className="grid grid-cols-1 gap-xs md:grid-cols-3" aria-label="Balances">
      <Card.Root size="sm">
        <Card.Description>Available</Card.Description>
        <Card.Value>{format(balance(wallet.holdings, "SOL"))} SOL</Card.Value>
        <Card.Description>
          {wallet.holdings
            .filter((h) => h.symbol !== "SOL")
            .slice(0, 3)
            .map((h) => `${format(h.amount)} ${h.symbol}`)
            .join(" · ")}
        </Card.Description>
      </Card.Root>
      <Card.Root size="sm">
        <Card.Description>Staked</Card.Description>
        <Card.Value>{format(staked)} SOL</Card.Value>
        <Card.Description>
          {stakedWith.length === 0
            ? "Nothing staked yet"
            : `With ${[...new Set(stakedWith)].join(", ")}`}
        </Card.Description>
      </Card.Root>
      <Card.Root size="sm">
        <Card.Description>Earning</Card.Description>
        <Card.Value>{earning[0] ?? "0"}</Card.Value>
        <Card.Description>
          {earning.length === 0
            ? "Nothing lent yet"
            : earning.length > 1
              ? `And ${earning.slice(1).join(" · ")}`
              : `About ${reserveFor(wallet.earn[0]?.asset ?? "")?.apy ?? 0}% a year`}
        </Card.Description>
      </Card.Root>
    </section>
  );
}

/// Each stake and loan, with the action that undoes it.
export function Positions(props: {
  wallet: WalletState;
  busy: boolean;
  onPick: (completion: Completion) => void;
}) {
  if (props.wallet.stakes.length === 0 && props.wallet.earn.length === 0) return null;

  const start = (id: ActionId, key: string, slots: Completion["slots"]) =>
    props.onPick({ id: `${id}-${key}`, label: actionOf(id).title, action: actionOf(id), slots });

  return (
    <section className="flex flex-col gap-xs" aria-labelledby="positions">
      <h2 id="positions" className="type-heading-xs text-strong">
        Positions
      </h2>
      <List.Root aria-label="Positions">
        {props.wallet.stakes.map((stake: StakePosition) => (
          <List.Item key={stake.id}>
            <List.Media>
              <Avatar.Root size="md" color="violet">
                <RiStackLine aria-hidden />
              </Avatar.Root>
            </List.Media>
            <List.Content>
              <List.Title>{format(stake.amount)} SOL staked</List.Title>
              <List.Description>With {stake.validator}</List.Description>
            </List.Content>
            <List.End>
              <Badge tone={STATUS[stake.status].tone}>{STATUS[stake.status].label}</Badge>
              {stake.status !== "deactivating" && (
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={props.busy}
                  onClick={() => start("unstake", stake.id, { position: stake.id })}
                >
                  Unstake
                </Button>
              )}
            </List.End>
          </List.Item>
        ))}
        {props.wallet.earn.map((position) => (
          <List.Item key={position.asset}>
            <List.Media>
              <Avatar.Root size="md" color={position.asset === "SOL" ? "violet" : "sky"}>
                <Avatar.Fallback>K</Avatar.Fallback>
              </Avatar.Root>
            </List.Media>
            <List.Content>
              <List.Title>
                {format(earnValue(position))} {position.asset} lent
              </List.Title>
              <List.Description>
                With Kamino Lend · about {reserveFor(position.asset)?.apy ?? 0}% a year
              </List.Description>
            </List.Content>
            <List.End>
              <Button
                size="sm"
                variant="secondary"
                disabled={props.busy}
                onClick={() =>
                  start("withdraw", position.asset, {
                    token: position.asset,
                    provider: PROVIDERS.kaminoLendWithdraw.name,
                  })
                }
              >
                Withdraw
              </Button>
            </List.End>
          </List.Item>
        ))}
      </List.Root>
    </section>
  );
}

export function Collectibles({ wallet }: { wallet: WalletState }) {
  if (wallet.collectibles.length === 0) return null;

  return (
    <section className="flex flex-col gap-xs" aria-labelledby="collectibles">
      <h2 id="collectibles" className="type-heading-xs text-strong">
        Collectibles
      </h2>
      <List.Root aria-label="Collectibles">
        {wallet.collectibles.map((collectible) => (
          <List.Item key={collectible.asset}>
            <List.Media>
              <Avatar.Root size="md" color="indigo">
                <RiImageLine aria-hidden />
              </Avatar.Root>
            </List.Media>
            <List.Content>
              <List.Title>{collectible.name}</List.Title>
              <List.Description>Metaplex Core · {short(collectible.asset)}</List.Description>
            </List.Content>
          </List.Item>
        ))}
      </List.Root>
    </section>
  );
}
