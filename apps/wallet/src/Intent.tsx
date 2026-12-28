import { rank } from "@intents/command";
import type { CommandContext, Scope } from "@intents/command/context";
import { fitPlacement, fitsOf, routeBase } from "@intents/command/fill/fit";
import { withCommand } from "@intents/command/history";
import { type Action, actionsIn } from "@intents/command/model/actions";
import { capitalized } from "@intents/command/model/inputs";
import { NOTHING_OFFERED, type Offered } from "@intents/command/model/offered";
import { commandAt, type Parsed, type Placement, parse } from "@intents/command/parse";
import { hintAt } from "@intents/command/suggest";
import { firstStep, type StepSplit } from "@intents/command/then";
import { wordsOf } from "@intents/command/words";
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
import { Link } from "@solana/ui/link";
import { Suggestion } from "@solana/ui/suggestion";
import {
  type MouseEvent,
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { loadHistory, saveHistory } from "@/devnet/kept-history";
import { useHistory } from "@/devnet/queries";
import { recentInterfaces } from "@/devnet/recent-interfaces";
import { namedText } from "@/names";
import { ACTION_SOURCES_HASH, sourcesOff } from "./action-sources";
import { CommandLine } from "./CommandLine";
import type { Landed, WalletState } from "./data";
import { EarlierSteps } from "./EarlierSteps";
import {
  type EarlierStep,
  earlierStep,
  membersOf,
  planningStep,
  walletAfter,
} from "./earlier-steps";
import { type Flow, type LandedCommand, useFlow } from "./Flow";
import { LandedCard } from "./LandedCard";
import { LandedNames, UnnamedLine } from "./NameAddresses";
import { CommandPreview } from "./Preview";
import { LABELS_ADD, PublicLabels } from "./PublicLabels";
import type { PlacedRoute } from "./RouteList";
import { NO_READINGS, type Readings, useFlowReadings } from "./readings";
import { type ContextOf, useStepPlanner } from "./StepPlanner";
import { XRay, type XRaySource } from "./XRay";

interface Props {
  scope: Scope;
  /** The name of the account that acts, which the line after a change of account names. */
  actingName?: string;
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

/// The commands that landed: the history that the box recalls, and the card under the box.
interface Landings {
  history: string[];
  landed: LandedCommand | null;
  clearLanded: () => void;
  onLanded: (activity: Landed, command: LandedCommand) => void;
}

/// `texts` are the commands of the plan, each of which the history keeps.
function useLandings(props: Props, texts: readonly string[]): Landings {
  const [history, setHistory] = useState(loadHistory);
  const [landed, setLanded] = useState<LandedCommand | null>(null);

  return {
    history,
    landed,
    clearLanded: () => setLanded(null),
    onLanded: (activity, command) => {
      const next = texts.reduce(withCommand, history);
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

/// What a command reads itself against, once the steps before it and the flow's answers are known.
/// The wallet also holds the tokens that an earlier step adds.
function useContextOf(props: Props): ContextOf {
  const vaultHistory = useHistory(props.wallet.vault);
  const recent = recentInterfaces(
    vaultHistory.data?.pages.flatMap((page) => page.transactions) ?? []
  );

  return (earlier, readings) => ({
    wallet: walletAfter(props.wallet, earlier),
    offered: props.wallet.offered ?? NOTHING_OFFERED,
    scope: props.scope,
    ...readings,
    earlier: membersOf(earlier),
    recent,
  });
}

/// `placement` of the first step of `text`, with the steps that a typed `then` starts after it.
function withLaterSteps(placement: Placement, text: string, split: StepSplit): Placement {
  if (split.next === null) return placement;

  const command = placement.text.trimEnd();
  const later = text.slice(split.command.length);
  return {
    ...placement,
    text: `${command} ${later}`,
    caret: Math.min(placement.caret, command.length),
  };
}

/// The command's text, the flow it drives, and the history of commands that landed.
function useCommand(props: Props) {
  const [text, setText] = useState("");
  const [earlier, setEarlier] = useState<readonly EarlierStep[]>([]);
  const [placement, setPlacement] = useState<Placement | null>(null);
  const [readings, setReadings] = useState<Readings>(NO_READINGS);
  const placedFits = useRef(new Set<string>());
  const [route, setRoute] = useState<PlacedRoute | null>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const contextOf = useContextOf(props);
  const context = contextOf(earlier, readings);
  const split = firstStep(text, context);
  const parsed = parse(wordsOf(split.command), context);
  const landings = useLandings(props, [...earlier.map((step) => step.text), text]);
  const flow = useFlow(parsed, context, earlier, landings.onLanded);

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
    if (placement !== null) place(withLaterSteps(placement, text, split));
  }, [found?.command, found?.fit]);

  useStepPlanner({ steps: earlier, contextOf, placedFits, settle: settleStep });

  // A landed plan clears the box for the next one. The landed card stays under the box.
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs once per landing.
  useEffect(() => {
    if (flow.phase === "done") leaveSteps([], "");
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

  /// A step that settles takes the place of the one that planned. A step that failed also sends the
  /// steps after it back to the box, so the person can edit the one that failed.
  function settleStep(position: number, from: EarlierStep, to: EarlierStep) {
    if (earlier[position] !== from) return;

    const before = earlier.slice(0, position);
    const later = earlier.slice(position + 1);
    if (to.kind !== "failed" || later.length === 0) return setEarlier([...before, to, ...later]);

    setEarlier([...before, to]);
    const restored = [...later.map((step) => step.text), text].filter((part) => part !== "");
    const joined = restored.join(" then ");
    place({ text: joined, caret: joined.length });
  }

  /// Keeps `steps` as the plan before the command that `text` starts.
  const leaveSteps = (steps: readonly EarlierStep[], text: string, caret = text.length) => {
    setEarlier(steps);
    place({ text, caret });
  };

  const acting = useActingChange(props.scope, () => {
    const kept = [...earlier.map((step) => step.text), text].filter((part) => part !== "");
    if (earlier.length > 0) {
      const joined = kept.join(" then ");
      setEarlier([]);
      written({ text: joined, caret: joined.length });
    }

    return kept.length > 0;
  });

  const started = useStartedCommand(props.started ?? null, input);
  if (started !== null) {
    written(started);
    acting.forget();
  }

  const write = (next: string) => {
    flow.reset();
    setText(next);
    acting.forget();
    if (next !== "") landings.clearLanded();
  };

  const { history, landed } = landings;
  return {
    text,
    split,
    parsed,
    context,
    flow,
    history,
    input,
    placement,
    place,
    placeStep: (next: Placement) => place(withLaterSteps(next, text, split)),
    write,
    landed,
    route,
    earlier,
    leaveSteps,
    actingChanged: acting.changed,
  };
}

/// A change of the account that acts, such as a move to a multisig's page. The steps go back into
/// the box, so each one plans again for the new account. `onChange` answers whether a command was
/// kept, which the composer then says once.
function useActingChange(scope: Scope, onChange: () => boolean) {
  const key = JSON.stringify(scope);
  const [actingFor, setActingFor] = useState(key);
  const [changed, setChanged] = useState(false);

  if (actingFor !== key) {
    setActingFor(key);
    setChanged(onChange());
  }

  return { changed, forget: () => setChanged(false) };
}

/// Moves the command between the box and the steps before it: `addStep` starts a next step,
/// `typedStep` keeps the first step before a typed `then` at once, or when its plan is ready if no
/// space follows the keyword yet, and `editLast` takes the last step back into the box. `null` when the plan cannot change that way.
function stepMoves(command: ReturnType<typeof useCommand>) {
  const { split, parsed, flow, earlier, leaveSteps, input } = command;
  const draft = flow.phase === "draft";
  const last = earlier.at(-1);
  const finished =
    draft && flow.preview.kind === "ready" && parsed.acting.scope === "wallet"
      ? earlierStep(split.command.trim(), parsed, flow.preview)
      : null;
  const waiting =
    draft && last?.kind !== "failed" ? planningStep(split.command.trim(), parsed) : null;
  const { next } = split;
  const moved = next === null ? null : /^\s/.test(next.text) ? waiting : finished;

  return {
    addStep: finished === null ? null : () => leaveSteps([...earlier, finished], ""),
    typedStep:
      moved === null || next === null
        ? null
        : () => {
            const rest = next.text.trimStart();
            const consumed = next.start + (next.text.length - rest.length);
            const caret = (input.current?.selectionStart ?? command.text.length) - consumed;
            leaveSteps([...earlier, moved], rest, Math.min(Math.max(caret, 0), rest.length));
          },
    editLast:
      draft && last !== undefined ? () => leaveSteps(earlier.slice(0, -1), last.text) : null,
  };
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
  const { addStep, typedStep, editLast } = stepMoves(command);
  const shown = flow.phase !== "draft" || flow.preview.kind === "ready";
  const chained = command.earlier.length > 0 || command.split.next !== null;

  // A typed `then` keeps the first step before the box at once. The step plans in the background.
  useLayoutEffect(() => typedStep?.());

  return (
    <section aria-label="Command" className="flex min-w-0 flex-col gap-sm">
      {command.actingChanged && (
        <p role="status" className="type-body-xs text-subtle">
          Now acting as {actingName(props)}. The command plans again for it.
        </p>
      )}

      <EarlierSteps steps={command.earlier} onEditLast={editLast} />

      <CommandLine
        inputRef={command.input}
        text={command.text}
        parsed={parsed}
        context={context}
        flow={flow}
        history={command.history}
        placement={command.placement}
        placeholder={command.earlier.length === 0 ? "What do you want to do?" : "Then what?"}
        commandEnd={command.split.command.length}
        stepNumber={chained ? command.earlier.length + 1 : null}
        onText={command.write}
        onPlace={command.placeStep}
        onEscape={onEscape}
        route={command.route}
        landed={
          command.landed !== null && command.text === "" ? (
            <>
              <LandedCard
                landed={command.landed}
                context={context}
                xray={source !== null}
                onXRay={command.landed.definition === null ? null : toggleXRay}
              />
              <LandedNames landed={command.landed} context={context} onLanded={props.onLanded} />
            </>
          ) : null
        }
      />

      <div aria-live="polite" className="flex min-w-0 flex-col">
        {parsed.action !== null && shown && (
          <CommandPreview
            parsed={parsed}
            flow={flow}
            context={context}
            xray={source !== null}
            onXRay={toggleXRay}
            commands={[...command.earlier.map((step) => step.text), command.split.command.trim()]}
            onNextStep={addStep}
            names={
              <UnnamedLine
                preview={flow.preview}
                phase={flow.phase}
                holdings={parsed.acting.holdings}
                context={context}
                onLanded={props.onLanded}
              />
            }
          />
        )}
      </div>

      {parsed.action?.id === LABELS_ADD && <PublicLabels />}

      {source !== null && <XRay source={source} wallet={props.wallet} onClose={closeXRay} />}

      {parsed.action === null && <NoActionMatch text={command.text} context={context} />}

      {parsed.action === null && (
        <ActionChips
          actions={rank(actionsIn(context.offered, context.scope.kind), context)}
          scope={props.scope}
          offered={context.offered}
          onStart={(action) => command.place(commandAt(action))}
        />
      )}
    </section>
  );
}

const actingName = (props: Props) =>
  props.scope.kind === "multisig" ? props.scope.name : (props.actingName ?? "your bunker");

/// Tells a person whose command matches no action that a source that is off may publish it.
export function NoActionMatch(props: { text: string; context: CommandContext }) {
  const { text, context } = props;
  const off = sourcesOff(context.offered);
  if (text.trim() === "" || off.length === 0) return null;
  if (hintAt(text, text.length, context).items.length > 0) return null;

  return (
    <p role="status" className="type-body-xs text-subtle">
      No action matches this command. The actions of {off.join(", ")} are off.{" "}
      <Link href={ACTION_SOURCES_HASH}>Turn them on in Action sources</Link>.
    </p>
  );
}

/// One chip per featured action, then the other offered actions behind "More". A chip writes only
/// the verb, so the person states every value. A chip keeps the focus in the bar.
function ActionChips(props: {
  actions: Action[];
  scope: Scope;
  offered: Offered;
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

  const off = sourcesOff(props.offered);

  return (
    <div className="flex flex-col gap-xs">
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
      {more && off.length > 0 && (
        <p className="type-body-xs text-subtle">
          The actions of {off.join(", ")} are off. Turn them on in{" "}
          <Link href={ACTION_SOURCES_HASH}>Action sources</Link>.
        </p>
      )}
    </div>
  );
}
