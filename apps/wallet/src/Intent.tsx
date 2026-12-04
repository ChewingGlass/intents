import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { type ReactNode, useEffect, useRef, useState } from "react";

import { SCOPE_ACTIONS, type Scope, type StartedAction } from "@/command/grammar";
import { loadHistory, saveHistory, withCommand } from "@/command/history";
import { baseSlots, commandAt, type Placement, parse } from "@/command/parse";
import { wordsOf } from "@/command/words";
import { CommandLine } from "./CommandLine";
import type { Landed } from "./data";
import {
  type Action,
  actionOf,
  isOffered,
  type Slots,
  type WalletState,
  withoutVersion,
} from "./data";
import { ActionFlow, useFlow } from "./Flow";
import { ACTION_ICONS, ForgetIcon, LabelIcon } from "./icons";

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

/// A big button. It names an interface, so a registry action can have one as well as a curated
/// action. The title and icon fall back to the action's.
interface CardSpec {
  interface: string;
  line: string;
  title?: string;
  icon?: ReactNode;
}

const card = (name: string, line: string, extra: Partial<CardSpec> = {}): CardSpec => ({
  interface: `chewing.glass/${name}`,
  line,
  ...extra,
});

/// Withdraw, unstake, buy and sell start from what the vault holds, or from the box.
const CARDS: Record<Scope["kind"], CardSpec[]> = {
  wallet: [
    card("token.transfer", "To a contact or any address"),
    card("labels.add", "Name an address in your book", { title: "Label", icon: <LabelIcon /> }),
    card("labels.remove", "Remove a name from your book", {
      title: "Forget",
      icon: <ForgetIcon />,
    }),
    card("token.swap", "Trade one token for another"),
    card("stake.delegate", "Earn staking rewards on SOL"),
    card("vault.deposit", "Lend tokens for interest"),
    card("token.create", "Your own token, minted to your vault"),
    card("token.launch", "A new token anyone can trade"),
    card("collectible.mint", "A collectible that your vault owns"),
  ],
  multisig: [
    card("multisig.propose", "A payment the members approve"),
    card("multisig.proposeAddMember", "Someone new who can vote"),
  ],
};

/// The command's text, the flow it drives, and the history of commands that landed. The text is
/// the one source of the slots: a card, a pick from the page or a form edit writes the command.
function useCommand(props: Props) {
  const [text, setText] = useState("");
  const [placement, setPlacement] = useState<Placement | null>(null);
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
  /// Writes a command from outside the box, and puts the box's caret where the placement says.
  const place = (next: Placement) => {
    write(next.text);
    setPlacement(next);
  };
  const placeAction = (action: Action, slots: Partial<Slots>) =>
    place(commandAt(action, { ...baseSlots(props.scope), ...slots }, props.wallet, props.scope));

  if (props.picked !== seen) {
    setSeen(props.picked);
    if (props.picked !== null) placeAction(props.picked.action, props.picked.slots);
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
    placement,
    write,
    placeAction,
    start: (action: Action) => {
      placeAction(action, {});
      input.current?.focus();
    },
    clear: () => {
      place({ text: "", caret: 0 });
      props.onPick(null);
      input.current?.focus();
    },
  };
}

/// The command line and the action it names.
export function IntentPanel(props: Props) {
  const { text, parsed, flow, history, input, placement, write, placeAction, start, clear } =
    useCommand(props);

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
        placement={placement}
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
          onSlots={(slots) => parsed.action !== null && placeAction(parsed.action, slots)}
          onClose={clear}
        />
      )}

      {props.developer && parsed.action === null && <RegistryList wallet={props.wallet} />}
    </section>
  );
}

/// The scope's action for a card's interface: a curated action, or else a registry action.
function cardAction(spec: CardSpec, wallet: WalletState, scope: Scope): Action | undefined {
  const named = (action: Action) => withoutVersion(action.interface) === spec.interface;
  const generic = (wallet.offered?.generic ?? []).filter((action) => action.scope === scope.kind);
  return SCOPE_ACTIONS[scope.kind].map(actionOf).find(named) ?? generic.find(named);
}

/// One card per common action, for people who would rather click than type, then one per action
/// that the registry offers and no card covers.
function ActionCards(props: Props & { onStart: (action: Action) => void }) {
  const cards = CARDS[props.scope.kind].flatMap((spec) => {
    const action = cardAction(spec, props.wallet, props.scope);
    if (action === undefined || !isOffered(props.wallet, action.interface, "interface")) return [];

    const shown = { title: spec.title ?? action.title, icon: spec.icon ?? ACTION_ICONS[action.id] };
    return [{ action, line: spec.line, ...shown }];
  });
  const carded = new Set(cards.map((entry) => entry.action));
  const generic = (props.wallet.offered?.generic ?? [])
    .filter((action) => action.scope === props.scope.kind && !carded.has(action))
    .map((action) => ({ action, line: action.description, title: action.title, icon: null }));

  return (
    <div className="flex flex-col gap-lg">
      <CardGrid cards={cards} onPick={props.onStart} />
      {generic.length > 0 && <RegistryCards cards={generic} onPick={props.onStart} />}
    </div>
  );
}

/// A card as the grid shows it.
interface ShownCard {
  action: Action;
  line: string;
  title: string;
  icon: ReactNode;
}

/// The actions that only the registry names, closed until the person asks for them, so the
/// common actions stay first.
function RegistryCards(props: { cards: ShownCard[]; onPick: (action: Action) => void }) {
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
/// An odd last card spans both columns at phone width, so the grid stays even.
function CardGrid(props: {
  cards: ShownCard[];
  onPick: (action: Action) => void;
  compact?: boolean;
}) {
  const columns = props.compact
    ? "sm:grid-cols-2 lg:grid-cols-3"
    : `grid-cols-2 ${props.cards.length > 4 ? "md:grid-cols-3" : ""}`;

  return (
    <div className={`grid grid-cols-1 gap-xs ${columns}`}>
      {props.cards.map(({ action, line, title, icon }) => (
        <Card.Root
          key={action.interface}
          size={props.compact ? "sm" : undefined}
          render={<button type="button" />}
          onClick={() => props.onPick(action)}
          className="text-start max-md:[&:last-child:nth-child(odd)]:col-span-2"
        >
          {!props.compact && (
            <span
              className="flex size-control-md items-center justify-center rounded-item bg-brand-subtle text-brand"
              aria-hidden
            >
              {icon}
            </span>
          )}
          <Card.Group>
            <Card.Title>{title}</Card.Title>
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
