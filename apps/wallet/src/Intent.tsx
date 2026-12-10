import {
  type RemixiconComponentType,
  RiAddLine,
  RiArrowLeftRightLine,
  RiCoinLine,
  RiDropLine,
  RiGroupLine,
  RiHandCoinLine,
  RiImageAddLine,
  RiPriceTag3Line,
  RiRocket2Line,
  RiSendPlaneLine,
  RiStackLine,
  RiUserAddLine,
} from "@remixicon/react";
import { rank } from "@sdp/intents-command";
import type { CommandContext, Scope } from "@sdp/intents-command/context";
import { fitPlacement, fitsOf, NO_FITS, routeBase } from "@sdp/intents-command/fill/fit";
import type { Matches } from "@sdp/intents-command/fill/prepare";
import { withCommand } from "@sdp/intents-command/history";
import { type Lookups, NO_LOOKUPS } from "@sdp/intents-command/lookups";
import { type Action, actionsIn } from "@sdp/intents-command/model/actions";
import { capitalized } from "@sdp/intents-command/model/inputs";
import { NOTHING_OFFERED } from "@sdp/intents-command/model/offered";
import { commandAt, type Parsed, type Placement, parse } from "@sdp/intents-command/parse";
import { NO_PROBES, type Probes } from "@sdp/intents-command/probes";
import { NO_QUOTES, type Quotes } from "@sdp/intents-command/quotes";
import { recentInterfaces } from "@sdp/intents-command/rank";
import { wordsOf } from "@sdp/intents-command/words";
import { Badge } from "@solana/ui/badge";
import { Card } from "@solana/ui/card";
import { Suggestion } from "@solana/ui/suggestion";
import {
  type Dispatch,
  type MouseEvent,
  type RefObject,
  type SetStateAction,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";

import { loadHistory, saveHistory } from "@/devnet/kept-history";
import { useHistory } from "@/devnet/queries";
import { namedText } from "@/names";
import { CommandLine } from "./CommandLine";
import type { Landed, WalletState } from "./data";
import { type Flow, type LandedCommand, useFlow } from "./Flow";
import { LandedCard } from "./LandedCard";
import { CommandPreview } from "./Preview";
import { LABELS_ADD, PublicLabels } from "./PublicLabels";
import type { PlacedRoute } from "./RouteList";
import { XRay, type XRaySource } from "./XRay";

interface Props {
  scope: Scope;
  developer: boolean;
  wallet: WalletState;
  onLanded: (landed: Landed) => void;
  /** A command that a page starts in the box, such as a vote on a proposal. */
  started?: Placement | null;
}

type Icon = RemixiconComponentType;

/// The featured actions of each page, by interface id, with their icons. This is product curation:
/// each chip's words come from its interface's display.
const FEATURED: Record<Scope["kind"], { id: string; icon: Icon }[]> = {
  wallet: [
    { id: "chewing.glass/token.transfer", icon: RiSendPlaneLine },
    { id: "chewing.glass/token.swap", icon: RiArrowLeftRightLine },
    { id: "chewing.glass/stake.delegate", icon: RiStackLine },
    { id: "chewing.glass/stake.liquid", icon: RiDropLine },
    { id: "chewing.glass/vault.deposit", icon: RiHandCoinLine },
    { id: LABELS_ADD, icon: RiPriceTag3Line },
    { id: "chewing.glass/token.create", icon: RiCoinLine },
    { id: "chewing.glass/token.launch", icon: RiRocket2Line },
    { id: "chewing.glass/collectible.mint", icon: RiImageAddLine },
  ],
  multisig: [
    { id: "chewing.glass/multisig.propose", icon: RiGroupLine },
    { id: "chewing.glass/multisig.proposeAddMember", icon: RiUserAddLine },
  ],
};

/// The flow's answers, which the context carries back to the box, so the next render reads the
/// command with them.
interface Readings {
  matches: Matches;
  fits: CommandContext["fits"];
  quotes: Quotes;
  lookups: Lookups;
  probes: Probes;
}

const NO_READINGS: Readings = {
  matches: new Map(),
  fits: NO_FITS,
  quotes: NO_QUOTES,
  lookups: NO_LOOKUPS,
  probes: NO_PROBES,
};

/// Keeps the flow's latest answers. A flow without probes keeps the last ones.
function useFlowReadings(flow: Flow, setReadings: Dispatch<SetStateAction<Readings>>) {
  useEffect(
    () => setReadings((current) => ({ ...current, matches: flow.matches })),
    [flow.matches, setReadings]
  );
  useEffect(
    () => setReadings((current) => ({ ...current, quotes: flow.quotes })),
    [flow.quotes, setReadings]
  );
  useEffect(
    () => setReadings((current) => ({ ...current, lookups: flow.lookups })),
    [flow.lookups, setReadings]
  );
  useEffect(() => {
    const probes = flow.probes;
    if (probes !== null) setReadings((current) => ({ ...current, probes }));
  }, [flow.probes, setReadings]);
}

/// The commands that landed: the history that the box recalls, and the card under the box.
interface Landings {
  history: string[];
  landed: LandedCommand | null;
  clearLanded: () => void;
  onLanded: (activity: Landed, command: LandedCommand) => void;
}

function useLandings(props: Props, text: string): Landings {
  const [history, setHistory] = useState(loadHistory);
  const [landed, setLanded] = useState<LandedCommand | null>(null);

  return {
    history,
    landed,
    clearLanded: () => setLanded(null),
    onLanded: (activity, command) => {
      const next = withCommand(history, text);
      setHistory(next);
      saveHistory(next);
      setLanded(command);
      const { scope } = props;
      const display = namedText(command.display, props.wallet, command.before, command.addresses);
      const title = scope.kind === "multisig" ? `${scope.name}: ${display}` : display;
      props.onLanded({ ...activity, activity: { ...activity.activity, title } });
    },
  };
}

/// A command that a page starts, once for each start, for the box to write during the render. A
/// focus during the render selects the old text, and that caret would replace the started one, so
/// the box takes the focus after the render.
function useStartedCommand(
  started: Placement | null,
  input: RefObject<HTMLTextAreaElement | null>
): Placement | null {
  const [seen, setSeen] = useState<Placement | null>(null);

  useEffect(() => {
    if (seen !== null) input.current?.focus();
  }, [seen, input]);

  if (started === seen) return null;

  setSeen(started);
  return started;
}

/// The command's text, the flow it drives, and the history of commands that landed.
function useCommand(props: Props) {
  const [text, setText] = useState("");
  const [placement, setPlacement] = useState<Placement | null>(null);
  const [readings, setReadings] = useState<Readings>(NO_READINGS);
  const placedFits = useRef(new Set<string>());
  const [route, setRoute] = useState<PlacedRoute | null>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const vaultHistory = useHistory(props.wallet.vault);
  const context: CommandContext<WalletState> = {
    wallet: props.wallet,
    offered: props.wallet.offered ?? NOTHING_OFFERED,
    scope: props.scope,
    ...readings,
    recent: recentInterfaces(vaultHistory.data?.pages.flatMap((page) => page.transactions) ?? []),
  };
  const parsed = parse(wordsOf(text), context);
  const landings = useLandings(props, text);
  const flow = useFlow(parsed, context, landings.onLanded);

  useFlowReadings(flow, setReadings);

  // A fit writes each command once, so a value that the person removes stays removed.
  const found = flow.fit;
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs once per fit.
  useEffect(() => {
    setReadings((current) => ({ ...current, fits: fitsOf(found?.fit) }));
    if (found === null || placedFits.current.has(found.command)) return;

    placedFits.current.add(found.command);
    if (found.fit.kind === "route")
      setRoute({ base: routeBase(parsed, found.fit), fit: found.fit });
    const placement = fitPlacement(parsed, found.fit, context);
    if (placement !== null) place(placement);
  }, [found?.command, found?.fit]);

  // A landed command clears the box for the next one. The landed card stays under the box.
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs once per landing.
  useEffect(() => {
    if (flow.phase === "done") place({ text: "", caret: 0 });
  }, [flow.phase]);

  const written = (next: Placement) => {
    flow.reset();
    setText(next.text);
    setPlacement(next);
  };
  const place = (next: Placement) => {
    written(next);
    input.current?.focus();
  };

  const started = useStartedCommand(props.started ?? null, input);
  if (started !== null) written(started);

  const write = (next: string) => {
    flow.reset();
    setText(next);
    if (next !== "") landings.clearLanded();
  };

  const { history, landed } = landings;
  return { text, parsed, context, flow, history, input, placement, place, write, landed, route };
}

/// What the X-ray shows: the command in the bar once it is planned, else the one that landed last.
function xraySource(
  command: ReturnType<typeof useCommand>,
  flow: Flow,
  parsed: Parsed
): XRaySource | null {
  const { landed } = command;
  if (flow.preview.kind === "ready" && parsed.action !== null) {
    return { ready: flow.preview, holdings: parsed.acting.holdings, landed: null };
  }

  if (landed === null || landed.definition === null || command.text !== "") return null;

  return {
    ready: landed.signed,
    holdings: landed.before,
    landed: { ...landed.run, signature: landed.signature, received: landed.received },
  };
}

/// The command bar, what it holds, and the actions that start a command.
export function IntentPanel(props: Props) {
  const command = useCommand(props);
  const { parsed, context, flow } = command;
  const [xray, setXray] = useState(false);
  const source = xray ? xraySource(command, flow, parsed) : null;
  const closeXRay = useCallback(() => setXray(false), []);
  const toggleXRay = () => setXray(source === null);
  const onEscape = () => (source !== null ? closeXRay() : command.place({ text: "", caret: 0 }));
  const shown = flow.phase !== "draft" || flow.preview.kind === "ready";

  return (
    <section aria-label="Command" className="flex min-w-0 flex-col gap-sm">
      <CommandLine
        inputRef={command.input}
        text={command.text}
        parsed={parsed}
        context={context}
        flow={flow}
        history={command.history}
        placement={command.placement}
        placeholder="What do you want to do?"
        onText={command.write}
        onPlace={command.place}
        onEscape={onEscape}
        route={command.route}
        landed={
          command.landed !== null && command.text === "" ? (
            <LandedCard
              landed={command.landed}
              context={context}
              xray={source !== null}
              onXRay={command.landed.definition === null ? null : toggleXRay}
            />
          ) : null
        }
      />

      {parsed.action !== null && shown && (
        <CommandPreview
          parsed={parsed}
          flow={flow}
          context={context}
          developer={props.developer}
          xray={source !== null}
          onXRay={toggleXRay}
        />
      )}

      {parsed.action?.id === LABELS_ADD && <PublicLabels />}

      {source !== null && <XRay source={source} wallet={props.wallet} onClose={closeXRay} />}

      {parsed.action === null && (
        <ActionChips
          actions={rank(actionsIn(context.offered, context.scope.kind), context)}
          scope={props.scope}
          onStart={(action) => command.place(commandAt(action))}
        />
      )}

      {props.developer && parsed.action === null && <RegistryList wallet={props.wallet} />}
    </section>
  );
}

/// One chip per featured action, then the other offered actions behind "More". A chip writes only
/// the verb, so the person states every value. A chip keeps the focus in the bar.
function ActionChips(props: {
  actions: Action[];
  scope: Scope;
  onStart: (action: Action) => void;
}) {
  const [more, setMore] = useState(false);
  const featured = FEATURED[props.scope.kind].flatMap((spec) => {
    const action = props.actions.find((candidate) => candidate.id === spec.id);
    return action === undefined ? [] : [{ action, icon: spec.icon }];
  });
  const shown = new Set(featured.map((chip) => chip.action.id));
  const others = props.actions.filter((action) => !shown.has(action.id));
  const keepFocus = (event: MouseEvent) => event.preventDefault();
  const chip = (action: Action, Shown: Icon | null) => (
    <Suggestion.Item
      key={action.id}
      icon={Shown === null ? undefined : <Shown aria-hidden className="text-brand" />}
      onMouseDown={keepFocus}
      onClick={() => props.onStart(action)}
    >
      {capitalized(action.phrase.verb)}
    </Suggestion.Item>
  );

  return (
    <Suggestion.Root aria-label="Actions">
      {featured.map(({ action, icon }) => chip(action, icon))}
      {more && others.map((action) => chip(action, null))}
      {others.length > 0 && (
        <Suggestion.Item
          icon={more ? undefined : <RiAddLine aria-hidden />}
          aria-expanded={more}
          className="text-subtle"
          onMouseDown={keepFocus}
          onClick={() => setMore(!more)}
        >
          {more ? "Fewer" : `More (${others.length})`}
        </Suggestion.Item>
      )}
    </Suggestion.Root>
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
