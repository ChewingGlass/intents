import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { useEffect, useRef, useState } from "react";

import type { Scope, StartedAction } from "@/command/grammar";
import { loadHistory, saveHistory, withCommand } from "@/command/history";
import { baseSlots, commandText, parse } from "@/command/parse";
import { wordsOf } from "@/command/words";
import { CommandLine } from "./CommandLine";
import type { Landed } from "./data";
import {
  type Action,
  type ActionId,
  actionOf,
  isOffered,
  type Slots,
  type WalletState,
} from "./data";
import { ActionFlow, useFlow } from "./Flow";
import { ACTION_ICONS } from "./icons";

interface Props {
  scope: Scope;
  title: string;
  description: string;
  developer: boolean;
  wallet: WalletState;
  onLanded: (landed: Landed) => void;
  /** An action that a position or a proposal starts. The box takes it as a command. */
  picked: StartedAction | null;
  onPick: (started: StartedAction | null) => void;
}

/// The big buttons. Withdraw, unstake, buy and sell start from what the vault holds, or from the picker.
const CARDS: Record<Scope["kind"], { id: ActionId; line: string }[]> = {
  wallet: [
    { id: "send", line: "To a contact or any address" },
    { id: "swap", line: "Trade one token for another" },
    { id: "stake", line: "Earn staking rewards on SOL" },
    { id: "deposit", line: "Lend tokens for interest" },
    { id: "createToken", line: "Your own token, minted to your vault" },
    { id: "launch", line: "A new token anyone can trade" },
    { id: "mint", line: "A collectible that your vault owns" },
  ],
  multisig: [
    { id: "propose", line: "A payment the members approve" },
    { id: "addMember", line: "Someone new who can vote" },
  ],
};

/// The command's text, the flow it drives, and the history of commands that landed. The text is
/// the one source of the slots: a card, a pick from the page or a form edit writes the command.
function useCommand(props: Props) {
  const [text, setText] = useState("");
  const [seen, setSeen] = useState<StartedAction | null>(null);
  const [history, setHistory] = useState(loadHistory);
  const input = useRef<HTMLInputElement>(null);
  const parsed = parse(wordsOf(text), props.wallet, props.scope);
  const flow = useFlow({
    action: parsed.action,
    slots: parsed.slots,
    wallet: props.wallet,
    onLanded: (landed) => {
      const next = withCommand(history, text);
      setHistory(next);
      saveHistory(next);
      props.onLanded(landed);
    },
  });

  const write = (next: string) => {
    flow.reset();
    setText(next);
  };
  const commandFor = (action: Action, slots: Partial<Slots>) =>
    commandText(action, { ...baseSlots(props.scope), ...slots }, props.wallet, props.scope);

  if (props.picked !== seen) {
    setSeen(props.picked);
    if (props.picked !== null) write(commandFor(props.picked.action, props.picked.slots));
  }

  useEffect(() => {
    if (props.picked !== null) input.current?.focus();
  }, [props.picked]);

  return {
    text,
    parsed,
    flow,
    history,
    input,
    write,
    start: (action: Action) => {
      write(commandFor(action, {}));
      input.current?.focus();
    },
    clear: () => {
      write("");
      props.onPick(null);
      input.current?.focus();
    },
  };
}

/// The command line and the action it names.
export function IntentPanel(props: Props) {
  const { text, parsed, flow, history, input, write, start, clear } = useCommand(props);

  return (
    <section className="flex min-w-0 flex-col gap-lg" aria-labelledby="intent-title">
      <div className="flex flex-col gap-2xs">
        <h2 id="intent-title" className="type-heading-lg text-strong">
          {props.title}
        </h2>
        <p className="type-body-sm text-subtle">{props.description}</p>
      </div>

      <CommandLine
        inputRef={input}
        text={text}
        parsed={parsed}
        wallet={props.wallet}
        scope={props.scope}
        flow={flow}
        history={history}
        placeholder={
          props.scope.kind === "wallet"
            ? "Type a command, such as send 5 usdc to bob"
            : "Type a command, such as approve #1"
        }
        onText={write}
        onClear={clear}
      />

      {parsed.action === null ? (
        <ActionCards {...props} onStart={start} />
      ) : (
        <ActionFlow
          action={parsed.action}
          slots={parsed.slots}
          flow={flow}
          wallet={props.wallet}
          developer={props.developer}
          onSlots={(slots) =>
            parsed.action !== null &&
            write(commandText(parsed.action, slots, props.wallet, props.scope))
          }
          onClose={clear}
        />
      )}

      {props.developer && parsed.action === null && <RegistryList wallet={props.wallet} />}
    </section>
  );
}

/// One card per common action, for people who would rather click than type, then one per action
/// that the registry offers and no curated card covers.
function ActionCards(props: Props & { onStart: (action: Action) => void }) {
  const curated = CARDS[props.scope.kind].flatMap(({ id, line }) => {
    const action = actionOf(id);
    return isOffered(props.wallet, action.interface, "interface") ? [{ action, line }] : [];
  });
  const generic = (props.wallet.offered?.generic ?? [])
    .filter((action) => action.scope === props.scope.kind)
    .map((action) => ({ action, line: action.description }));
  const pick = props.onStart;

  return (
    <div className="flex flex-col gap-lg">
      <CardGrid cards={curated} onPick={pick} />
      {generic.length > 0 && <RegistryCards cards={generic} onPick={pick} />}
    </div>
  );
}

/// The actions that only the registry names, closed until the person asks for them, so the
/// common actions stay first.
function RegistryCards(props: {
  cards: { action: Action; line: string }[];
  onPick: (action: Action) => void;
}) {
  const [open, setOpen] = useState(false);

  return (
    <div className="flex flex-col gap-xs">
      <Button variant="secondary" size="sm" className="self-start" onClick={() => setOpen(!open)}>
        {open ? "Fewer actions" : `More from the registry (${props.cards.length})`}
      </Button>
      {open && <CardGrid cards={props.cards} onPick={props.onPick} compact />}
    </div>
  );
}

/// `compact` cards drop the icon, for actions that only the registry names.
function CardGrid(props: {
  cards: { action: Action; line: string }[];
  onPick: (action: Action) => void;
  compact?: boolean;
}) {
  const columns = props.compact
    ? "sm:grid-cols-2 lg:grid-cols-3"
    : `grid-cols-2 ${props.cards.length > 4 ? "md:grid-cols-3" : ""}`;

  return (
    <div className={`grid grid-cols-1 gap-xs ${columns}`}>
      {props.cards.map(({ action, line }) => (
        <Card.Root
          key={action.interface}
          size={props.compact ? "sm" : undefined}
          render={<button type="button" />}
          onClick={() => props.onPick(action)}
          className="text-start"
        >
          {!props.compact && (
            <span
              className="flex size-control-md items-center justify-center rounded-item bg-brand-subtle text-brand"
              aria-hidden
            >
              {ACTION_ICONS[action.id]}
            </span>
          )}
          <Card.Group>
            <Card.Title>{action.title}</Card.Title>
            <Card.Description>{line}</Card.Description>
          </Card.Group>
        </Card.Root>
      ))}
    </div>
  );
}

/// Every implementation that the registry offers, as the page read it.
function RegistryList(props: { wallet: WalletState }) {
  const implementations = [...(props.wallet.offered?.implementations ?? [])].sort();

  return (
    <Card.Root size="sm" variant="outlined">
      <Card.Row>
        <Card.Title>What the registry offers this vault</Card.Title>
        <Badge tone="neutral">{implementations.length} implementations</Badge>
      </Card.Row>
      <ul className="flex flex-col gap-2xs">
        {implementations.map((implementation) => (
          <li key={implementation} className="type-mono-sm text-strong break-all">
            {implementation}
          </li>
        ))}
      </ul>
    </Card.Root>
  );
}
