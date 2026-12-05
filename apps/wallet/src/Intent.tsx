import {
  RiArrowLeftRightFill,
  RiArrowLeftRightLine,
  RiCoinFill,
  RiCoinLine,
  RiCoinsFill,
  RiCoinsLine,
  RiDropFill,
  RiDropLine,
  RiGroupFill,
  RiGroupLine,
  RiHandCoinFill,
  RiHandCoinLine,
  RiImageAddFill,
  RiImageAddLine,
  RiPriceTag3Fill,
  RiPriceTag3Line,
  RiRocket2Fill,
  RiRocket2Line,
  RiSendPlaneFill,
  RiSendPlaneLine,
  RiStackFill,
  RiStackLine,
  RiUserAddFill,
  RiUserAddLine,
} from "@remixicon/react";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { ChatEvent } from "@solana/ui/chat-event";
import { icon } from "@solana/ui/icon";
import { Link } from "@solana/ui/link";
import { type ReactNode, useEffect, useRef, useState } from "react";

import type { CommandContext, Scope } from "@/command/context";
import { loadHistory, saveHistory, withCommand } from "@/command/history";
import { commandAt, type Placement, parse } from "@/command/parse";
import { templateOf } from "@/command/template";
import { wordsOf } from "@/command/words";
import type { Matches } from "@/fill/prepare";
import { type Action, actionsIn } from "@/model/actions";
import { capitalized } from "@/model/inputs";
import { NOTHING_OFFERED } from "@/model/offered";
import { CommandLine } from "./CommandLine";
import type { Landed, WalletState } from "./data";
import { type Flow, useFlow } from "./Flow";
import { CommandPreview } from "./Preview";

const RiArrowLeftRightIcon = icon(RiArrowLeftRightLine, RiArrowLeftRightFill);
const RiCoinIcon = icon(RiCoinLine, RiCoinFill);
const RiDropIcon = icon(RiDropLine, RiDropFill);
const CoinsIcon = icon(RiCoinsLine, RiCoinsFill);
const RiGroupIcon = icon(RiGroupLine, RiGroupFill);
const RiHandCoinIcon = icon(RiHandCoinLine, RiHandCoinFill);
const RiImageAddIcon = icon(RiImageAddLine, RiImageAddFill);
const RiPriceTag3Icon = icon(RiPriceTag3Line, RiPriceTag3Fill);
const RiRocket2Icon = icon(RiRocket2Line, RiRocket2Fill);
const RiSendPlaneIcon = icon(RiSendPlaneLine, RiSendPlaneFill);
const RiStackIcon = icon(RiStackLine, RiStackFill);
const RiUserAddIcon = icon(RiUserAddLine, RiUserAddFill);

interface Props {
  scope: Scope;
  title: string;
  description: string;
  developer: boolean;
  wallet: WalletState;
  onLanded: (landed: Landed) => void;
  /** A command that a page starts in the box, such as a vote on a proposal. */
  started?: Placement | null;
}

/// The featured actions of each page, by interface id, with their icons. This is product curation:
/// the title of each card comes from its interface's display.
const FEATURED: Record<Scope["kind"], { id: string; icon: ReactNode }[]> = {
  wallet: [
    { id: "chewing.glass/token.transfer", icon: <RiSendPlaneIcon /> },
    { id: "chewing.glass/labels.add", icon: <RiPriceTag3Icon /> },
    { id: "chewing.glass/stake.liquid", icon: <RiDropIcon /> },
    { id: "chewing.glass/token.swap", icon: <RiArrowLeftRightIcon /> },
    { id: "chewing.glass/stake.delegate", icon: <RiStackIcon /> },
    { id: "chewing.glass/vault.deposit", icon: <RiHandCoinIcon /> },
    { id: "chewing.glass/token.create", icon: <RiCoinIcon /> },
    { id: "chewing.glass/token.launch", icon: <RiRocket2Icon /> },
    { id: "chewing.glass/collectible.mint", icon: <RiImageAddIcon /> },
  ],
  multisig: [
    { id: "chewing.glass/multisig.propose", icon: <RiGroupIcon /> },
    { id: "chewing.glass/multisig.proposeAddMember", icon: <RiUserAddIcon /> },
  ],
};

/// The command's text, the flow it drives, and the history of commands that landed.
function useCommand(props: Props) {
  const [text, setText] = useState("");
  const [placement, setPlacement] = useState<Placement | null>(null);
  const [seen, setSeen] = useState<Placement | null>(null);
  const [history, setHistory] = useState(loadHistory);
  const [matches, setMatches] = useState<Matches>(new Map());
  const [landed, setLanded] = useState<LandedEntry | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const context: CommandContext = {
    wallet: props.wallet,
    offered: props.wallet.offered ?? NOTHING_OFFERED,
    scope: props.scope,
    matches,
  };
  const parsed = parse(wordsOf(text), context);
  const flow = useFlow(parsed, context, (landed) => {
    const next = withCommand(history, text);
    setHistory(next);
    saveHistory(next);
    setLanded({ title: landed.activity.title, signature: landed.activity.signature ?? "" });
    props.onLanded(landed);
  });

  useEffect(() => setMatches(flow.matches), [flow.matches]);

  // A landed command clears the box for the next one. The landed line stays under the box.
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs once per landing.
  useEffect(() => {
    if (flow.phase === "done") place({ text: "", caret: 0 });
  }, [flow.phase]);

  const place = (next: Placement) => {
    flow.reset();
    setText(next.text);
    setPlacement(next);
    input.current?.focus();
  };

  const started = props.started ?? null;
  if (started !== seen) {
    setSeen(started);
    if (started !== null) place(started);
  }

  const write = (next: string) => {
    flow.reset();
    setText(next);
  };

  return { text, parsed, context, flow, history, input, placement, place, write, landed };
}

/// The command line and the preview of the command it holds.
export function IntentPanel(props: Props) {
  const command = useCommand(props);
  const { parsed, context, flow } = command;
  const clear = () => command.place({ text: "", caret: 0 });

  return (
    <section className="flex min-w-0 flex-col gap-lg" aria-labelledby="intent-title">
      <div className="flex flex-col gap-2xs">
        <h2 id="intent-title" className="type-heading-lg text-strong">
          {props.title}
        </h2>
        <p className="type-body-sm text-subtle">{props.description}</p>
      </div>

      <CommandLine
        inputRef={command.input}
        text={command.text}
        parsed={parsed}
        context={context}
        flow={flow}
        history={command.history}
        placement={command.placement}
        placeholder={
          props.scope.kind === "wallet"
            ? "Type a command, such as send 1 sol to bob"
            : "Type a command, such as approve transaction #1"
        }
        onText={command.write}
        onClear={clear}
      />

      {command.landed !== null && command.text === "" && <LandedLine landed={command.landed} />}

      {parsed.action === null ? (
        <ActionCards
          actions={actionsIn(context.offered, context.scope.kind)}
          scope={props.scope}
          onStart={(action) => command.place(commandAt(action))}
        />
      ) : (
        hasPreview(flow) && (
          <CommandPreview
            parsed={parsed}
            flow={flow}
            wallet={props.wallet}
            developer={props.developer}
            onClose={clear}
          />
        )
      )}

      {props.developer && parsed.action === null && <RegistryList wallet={props.wallet} />}
    </section>
  );
}

/// The chips under the box show what a command lacks and why it fails, so the card shows only a
/// plan in progress, a text to sign, or a signing.
function hasPreview(flow: Flow): boolean {
  return (
    flow.phase !== "draft" || flow.preview.kind === "planning" || flow.preview.kind === "ready"
  );
}

interface LandedEntry {
  title: string;
  signature: string;
}

const EXPLORER = (signature: string) =>
  `https://explorer.solana.com/tx/${signature}?cluster=devnet`;

/// The last command that landed, until the person starts the next one.
function LandedLine({ landed }: { landed: LandedEntry }) {
  return (
    <ChatEvent.Root>
      <CoinsIcon aria-hidden />
      <ChatEvent.Text className="wrap-anywhere">{landed.title}: landed on devnet</ChatEvent.Text>
      <Link href={EXPLORER(landed.signature)}>View on explorer</Link>
    </ChatEvent.Root>
  );
}

interface ShownCard {
  action: Action;
  icon: ReactNode;
}

/// One card per featured action, then the other offered actions under "More from the registry".
function ActionCards(props: {
  actions: Action[];
  scope: Scope;
  onStart: (action: Action) => void;
}) {
  const featured = FEATURED[props.scope.kind].flatMap((spec) => {
    const action = props.actions.find((candidate) => candidate.id === spec.id);
    return action === undefined ? [] : [{ action, icon: spec.icon }];
  });
  const shown = new Set(featured.map((card) => card.action.id));
  const others = props.actions
    .filter((action) => !shown.has(action.id))
    .map((action) => ({ action, icon: null }));

  return (
    <div className="flex flex-col gap-lg">
      <CardGrid cards={featured} onPick={props.onStart} />
      {others.length > 0 && <RegistryCards cards={others} onPick={props.onStart} />}
    </div>
  );
}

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

/// `compact` cards drop the icon. An odd last card spans both columns at phone width.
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
      {props.cards.map(({ action, icon: shownIcon }) => (
        <Card.Root
          key={action.id}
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
              {shownIcon}
            </span>
          )}
          <Card.Group>
            <Card.Title>{capitalized(action.phrase.verb)}</Card.Title>
            <Card.Description>{templateOf(action.phrase.steps).join(" ")}</Card.Description>
          </Card.Group>
        </Card.Root>
      ))}
    </div>
  );
}

/// Every implementation that the registry offers, as the page read it.
function RegistryList(props: { wallet: WalletState }) {
  const implementations = [...(props.wallet.offered?.implementations.values() ?? [])]
    .flat()
    .map((entry) => `${entry.id}@${entry.version}`)
    .sort();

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
