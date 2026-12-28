import { heldText, numberBalanceText, SOL_DECIMALS } from "@intents/command/model/holdings";
import { capitalized } from "@intents/command/model/inputs";
import { STAKE_KIND } from "@intents/command/model/live";
import { placeName, type StakeStatus } from "@intents/command/model/wallet";
import { RiDropLine, RiImageLine, RiStackLine } from "@remixicon/react";
import { Address } from "@solana/ui/address";
import { Avatar } from "@solana/ui/avatar";
import { Badge } from "@solana/ui/badge";
import { Card } from "@solana/ui/card";
import { List } from "@solana/ui/list";
import { useTokenImage } from "@/devnet/token-image";
import { Panel } from "@/Panel";
import type { Collectible, WalletState } from "./data";
import type { StakePosition, ValuedPosition } from "./positions";
import { RowActions, type RowCommands } from "./RowActions";
import { listedHoldings, SOL_MINT, solBalance } from "./tokens";

const STATUS: Record<StakeStatus, { label: string; tone: "success" | "info" | "warning" }> = {
  activating: { label: "Activating", tone: "info" },
  active: { label: "Earning", tone: "success" },
  deactivating: { label: "Unstaking", tone: "warning" },
  inactive: { label: "Ready to withdraw", tone: "info" },
};

const solText = (value: number) => numberBalanceText(value, SOL_DECIMALS);

/// A lent amount in the asset that it is valued in. An asset that the vault does not hold counts
/// as SOL.
function lentText(position: ValuedPosition, wallet: WalletState): string {
  const decimals = wallet.holdings.find((h) => h.mint === position.asset)?.decimals ?? SOL_DECIMALS;

  return `${numberBalanceText(position.value, decimals)} ${position.symbol}`;
}

/// The three balances a person checks first: what they can spend, what is staked, what is earning.
export function BalanceCards({ wallet }: { wallet: WalletState }) {
  const native = wallet.stakes.filter((s) => s.status === "activating" || s.status === "active");
  const staked =
    native.reduce((total, s) => total + s.amount, 0) +
    wallet.liquid.reduce((total, stake) => total + stake.value, 0);
  const stakedWith = [
    ...native.map((s) => placeName(s.vote, wallet)),
    ...wallet.liquid.map((stake) => stake.label),
  ];
  const withdrawable = wallet.stakes
    .filter((s) => s.status === "inactive")
    .reduce((total, s) => total + s.amount, 0);
  const stakedWords = [
    ...(stakedWith.length === 0 ? [] : [`With ${[...new Set(stakedWith)].join(", ")}`]),
    ...(withdrawable === 0 ? [] : [`${solText(withdrawable)} SOL ready to withdraw`]),
  ];
  const earning = wallet.earn.map((p) => lentText(p, wallet));
  const lentWith = [...new Set(wallet.earn.map((p) => p.label))].join(", ");

  return (
    <section className="grid grid-cols-1 gap-xs md:grid-cols-3" aria-label="Balances">
      <Panel size="sm" className="min-w-0">
        <Card.Description>Available</Card.Description>
        <Card.Value className="wrap-anywhere">
          {heldText(solBalance(wallet.holdings))} SOL
        </Card.Value>
        <Card.Description className="wrap-anywhere">
          {listedHoldings(wallet.holdings, wallet.positionTokens)
            .filter((h) => h.mint !== SOL_MINT)
            .slice(0, 3)
            .map((h) => `${heldText(h)} ${h.symbol}`)
            .join(" · ")}
        </Card.Description>
      </Panel>
      <Panel size="sm" className="min-w-0">
        <Card.Description>Staked</Card.Description>
        <Card.Value className="wrap-anywhere">{solText(staked)} SOL</Card.Value>
        <Card.Description className="wrap-anywhere">
          {stakedWords.length === 0 ? "Nothing staked yet" : stakedWords.join(" · ")}
        </Card.Description>
      </Panel>
      <Panel size="sm" className="min-w-0">
        <Card.Description>Earning</Card.Description>
        <Card.Value className="wrap-anywhere">{earning[0] ?? "0"}</Card.Value>
        <Card.Description className="wrap-anywhere">
          {earning.length === 0
            ? "Nothing lent yet"
            : earning.length > 1
              ? `And ${earning.slice(1).join(" · ")}`
              : `With ${lentWith}`}
        </Card.Description>
      </Panel>
    </section>
  );
}

/// Each stake, loan and held position. The box undoes one: its stake account or its vault is a
/// suggestion there. A row starts the actions that take its stake account or its held token.
export function Positions(props: { wallet: WalletState; commands?: RowCommands }) {
  const { stakes, earn, positions } = props.wallet;
  if (stakes.length === 0 && earn.length === 0 && positions.length === 0) return null;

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
              <List.Title>
                {solText(stake.amount)} SOL {stake.status === "inactive" ? "unstaked" : "staked"}
              </List.Title>
              <List.Description>
                With {placeName(stake.vote, props.wallet)} ·{" "}
                <Address value={stake.account} size="xs" />
              </List.Description>
            </List.Content>
            <List.End>
              <Badge tone={STATUS[stake.status].tone}>{STATUS[stake.status].label}</Badge>
            </List.End>
            {props.commands !== undefined && (
              <List.Actions>
                <RowActions
                  row={{
                    kind: "position",
                    address: stake.account,
                    name: null,
                    labelKind: STAKE_KIND,
                  }}
                  commands={props.commands}
                  hintLabel={false}
                />
              </List.Actions>
            )}
          </List.Item>
        ))}
        {props.wallet.earn.map((position) => (
          <List.Item key={position.place}>
            <List.Media>
              <Avatar.Root size="md" color={position.asset === SOL_MINT ? "violet" : "sky"}>
                <Avatar.Fallback>{position.label.slice(0, 1)}</Avatar.Fallback>
              </Avatar.Root>
            </List.Media>
            <List.Content>
              <List.Title>{lentText(position, props.wallet)} lent</List.Title>
              <List.Description>
                With {position.label} · <Address value={position.place} size="xs" />
              </List.Description>
            </List.Content>
          </List.Item>
        ))}
        {positions.map((position) => (
          <List.Item key={position.mint}>
            <List.Media>
              <Avatar.Root size="md" color="teal">
                <RiDropLine aria-hidden />
              </Avatar.Root>
            </List.Media>
            <List.Content>
              <List.Title>
                {position.label} · <Address value={position.mint} size="xs" />
              </List.Title>
              <List.Description className="wrap-anywhere">{position.detail}</List.Description>
            </List.Content>
            {props.commands !== undefined && (
              <List.Actions>
                <RowActions
                  row={{
                    kind: "position",
                    address: position.mint,
                    name: null,
                    labelKind: position.labelKind,
                  }}
                  commands={props.commands}
                  hintLabel={false}
                />
              </List.Actions>
            )}
          </List.Item>
        ))}
      </List.Root>
    </section>
  );
}

export function Collectibles({
  wallet,
  commands,
}: {
  wallet: WalletState;
  commands?: RowCommands;
}) {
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
              <CollectibleImage collectible={collectible} />
            </List.Media>
            <List.Content>
              <List.Title>{collectible.name}</List.Title>
              <List.Description>
                {capitalized(collectible.source)} · <Address value={collectible.asset} size="xs" />
              </List.Description>
            </List.Content>
            {commands !== undefined && (
              <List.Actions>
                <RowActions
                  row={{ kind: "collectible", address: collectible.asset, name: collectible.name }}
                  commands={commands}
                  hintLabel={false}
                />
              </List.Actions>
            )}
          </List.Item>
        ))}
      </List.Root>
    </section>
  );
}

/// The collectible's image from its metadata, or an image icon until it loads or when it has none.
function CollectibleImage({ collectible }: { collectible: Collectible }) {
  const image = useTokenImage(collectible);

  return (
    <Avatar.Root size="md" shape="square" color="indigo">
      {image !== null && <Avatar.Image src={image} alt="" referrerPolicy="no-referrer" />}
      <Avatar.Fallback>
        <RiImageLine aria-hidden />
      </Avatar.Fallback>
    </Avatar.Root>
  );
}
