import { Badge } from "@solana/ui/badge";
import { Card } from "@solana/ui/card";
import { useEffect, useRef } from "react";

import { IntentPicker } from "./Composer";
import type { Completion, Scope } from "./completions";
import type { Landed } from "./data";
import {
  ACTIONS,
  type ActionId,
  actionOf,
  NATIVE_STAKE_IMPLEMENTATION,
  type WalletState,
} from "./data";
import { ActionFlow } from "./Flow";
import { ACTION_ICONS } from "./icons";
import { LIQUID_STAKE_INTERFACE, STAKE_POOLS } from "./positions";
import { PROVIDERS } from "./providers";

interface Props {
  scope: Scope;
  title: string;
  description: string;
  developer: boolean;
  wallet: WalletState;
  nonce: number;
  onLanded: (landed: Landed) => void;
  /** The action in progress. The page owns it, so a position or a proposal can start one here. */
  picked: Completion | null;
  onPick: (completion: Completion | null) => void;
}

/// The big buttons. Withdraw, unstake, buy and sell start from what the vault holds, or from the picker.
const CARDS: Record<Scope["kind"], { id: ActionId; line: string }[]> = {
  wallet: [
    { id: "send", line: "To a contact or any address" },
    { id: "swap", line: "Trade one token for another" },
    { id: "stake", line: "Earn staking rewards on SOL" },
    { id: "deposit", line: "Lend tokens for interest" },
    { id: "launch", line: "A new token anyone can trade" },
    { id: "mint", line: "A collectible that your vault owns" },
  ],
  multisig: [
    { id: "propose", line: "A payment the members approve" },
    { id: "addMember", line: "Someone new who can vote" },
  ],
};

export function IntentPanel(props: Props) {
  const flowRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (props.picked !== null)
      flowRef.current?.scrollIntoView({ behavior: "smooth", block: "nearest" });
  }, [props.picked?.id]);

  return (
    <section className="flex min-w-0 flex-col gap-lg" aria-labelledby="intent-title">
      <div className="flex flex-col gap-2xs">
        <h2 id="intent-title" className="type-heading-lg text-strong">
          {props.title}
        </h2>
        <p className="type-body-sm text-subtle">{props.description}</p>
      </div>

      <IntentPicker
        wallet={props.wallet}
        scope={props.scope}
        icons={ACTION_ICONS}
        onPick={props.onPick}
      />

      {props.picked === null ? (
        <ActionCards {...props} />
      ) : (
        <div ref={flowRef}>
          <ActionFlow
            key={props.picked.id}
            completion={props.picked}
            {...props}
            onClose={() => props.onPick(null)}
          />
        </div>
      )}

      {props.developer && props.picked === null && <RegistryList />}
    </section>
  );
}

/// One card per common action, for people who would rather click than type.
function ActionCards(props: Props) {
  const multisigSlot = props.scope.kind === "multisig" ? { multisig: props.scope.name } : {};
  const cards = CARDS[props.scope.kind];

  return (
    <div className={`grid grid-cols-2 gap-xs ${cards.length > 4 ? "md:grid-cols-3" : ""}`}>
      {cards.map(({ id, line }) => {
        const action = actionOf(id);
        return (
          <Card.Root
            key={id}
            render={<button type="button" />}
            onClick={() =>
              props.onPick({
                id: `card-${id}-${Date.now()}`,
                label: action.title,
                action,
                slots: multisigSlot,
              })
            }
            className="text-start"
          >
            <span
              className="flex size-control-md items-center justify-center rounded-item bg-brand-subtle text-brand"
              aria-hidden
            >
              {ACTION_ICONS[id]}
            </span>
            <Card.Group>
              <Card.Title>{action.title}</Card.Title>
              <Card.Description>{line}</Card.Description>
            </Card.Group>
          </Card.Root>
        );
      })}
    </div>
  );
}

/// Every implementation the vault can pick, under the interface it serves.
function RegistryList() {
  const fixed = ACTIONS.flatMap((action) =>
    action.implementation === null
      ? []
      : [{ interface: action.interface, implementation: action.implementation }]
  );
  const picked = Object.values(PROVIDERS).map((provider) => ({
    interface: actionOf(provider.action).interface,
    implementation: provider.implementation,
  }));
  const pools = STAKE_POOLS.flatMap((target) =>
    target.kind === "pool"
      ? [{ interface: LIQUID_STAKE_INTERFACE, implementation: target.implementation }]
      : []
  );
  const entries = [
    ...fixed,
    { interface: actionOf("stake").interface, implementation: NATIVE_STAKE_IMPLEMENTATION },
    ...pools,
    ...picked,
  ];

  return (
    <Card.Root size="sm" variant="outlined">
      <Card.Row>
        <Card.Title>What the registry offers this vault</Card.Title>
        <Badge tone="neutral">{entries.length} implementations</Badge>
      </Card.Row>
      <ul className="flex flex-col gap-2xs">
        {entries.map((entry) => (
          <li
            key={entry.implementation}
            className="flex flex-wrap items-baseline justify-between gap-xs"
          >
            <span className="type-mono-sm text-strong">{entry.implementation}</span>
            <span className="type-mono-sm text-subtle">{entry.interface}</span>
          </li>
        ))}
      </ul>
    </Card.Root>
  );
}
