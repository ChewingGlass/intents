import type { InterfaceDefinition } from "@intents/client/service";
import { rank } from "@intents/command";
import type { CommandContext, Scope } from "@intents/command/context";
import { fitPlacement, fitsOf, routeBase } from "@intents/command/fill/fit";
import { withCommand } from "@intents/command/history";
import { type Action, actionsIn } from "@intents/command/model/actions";
import { capitalized } from "@intents/command/model/inputs";
import { NOTHING_OFFERED, type Offered } from "@intents/command/model/offered";
import { commandAt, type Parsed, type Placement, parse } from "@intents/command/parse";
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
  type ReactNode,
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
import { typedTitle } from "@/model/display-title";
import { namedText } from "@/names";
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
import { LandedLabels, UnlabeledLine } from "./LabelAddresses";
import { LabelWaitFollowUp } from "./LabelWaitFollowUp";
import { LandedCard } from "./LandedCard";
import { PHONE_QUERY, useMediaQuery } from "./media";
import { CommandPreview } from "./Preview";
import { LABELS_ADD, PublicLabels } from "./PublicLabels";
import type { PlacedRoute } from "./RouteList";
import { ResumePrompt, RunFirstPrompt } from "./RunFirstPrompt";
import { NO_READINGS, type Readings, useFlowReadings } from "./readings";
import { NotAllowedHint, PublisherTie } from "./ScopeHint";
import { type ContextOf, useStepPlanner } from "./StepPlanner";
import { XRay, type XRaySource } from "./XRay";

interface Props {
  scope: Scope;
  wallet: WalletState;
  onLanded: (landed: Landed) => void;
  /** A command that a page starts in the box, such as a vote on a proposal. */
  started?: Placement | null;
  /** The labels page has its own form and its own warning that labels are public. */
  onLabelsPage?: boolean;
  surface?: Surface;
  /// Whether a later landing of the page shows its own card. The bar's card then hides, so that its
  /// balances do not show the change of that landing.
  landedElsewhere?: boolean;
}

/// A page whose bar offers some of the wallet's actions, such as the scope page.
export interface Surface {
  /// The question above the bar, which also names the bar.
  label: string;
  placeholder: string;
  offers: (definition: InterfaceDefinition) => boolean;
  /// What the page shows under an empty bar, in place of the featured actions. `place` writes a
  /// command in the bar.
  ideas: (
    actions: Action[],
    place: (placement: Placement) => void,
    context: CommandContext<WalletState>
  ) => ReactNode;
  /// What the page says under a text that names no action.
  unmatched: (text: string) => ReactNode;
}

/// The offer of `surface`. A read interface stays, because an offered action can read it.
export function surfaced(offered: Offered, surface: Surface | undefined): Offered {
  if (surface === undefined) return offered;

  const kept = [...offered.definitions].filter(
    ([, definition]) => definition.read === true || surface.offers(definition)
  );
  return { ...offered, definitions: new Map(kept) };
}

type Icon = RemixiconComponentType;

/// The featured actions of each page, by interface id, with their icons. This is product curation:
/// each chip's words come from its interface's display.
const FEATURED: Record<Scope["kind"], { id: string; icon: Icon }[]> = {
  wallet: [
    { id: "solana.org/token.transfer", icon: RiSendPlaneLine },
    { id: "solana.org/token.swap", icon: RiArrowLeftRightLine },
    { id: "solana.org/stake.delegate", icon: RiStackLine },
    { id: "solana.org/stake.liquid", icon: RiDropLine },
    { id: "solana.org/vault.deposit", icon: RiHandCoinLine },
    { id: LABELS_ADD, icon: RiPriceTag3Line },
    { id: "solana.org/token.create", icon: RiCoinLine },
    { id: "chewing.glass/token.launch", icon: RiRocket2Line },
    { id: "chewing.glass/collectible.mint", icon: RiImageAddLine },
  ],
  multisig: [
    { id: "solana.org/multisig.propose", icon: RiGroupLine },
    { id: "solana.org/multisig.proposeAddMember", icon: RiUserAddLine },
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
      const typed = typedTitle(command.display, command.signed.planned.intents, props.wallet);
      const display = namedText(typed, props.wallet, command.before, command.addresses);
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
    offered: surfaced(props.wallet.offered ?? NOTHING_OFFERED, props.surface),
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
  /// The refused command that waits for the action that runs first.
  const [resume, setResume] = useState<string | null>(null);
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

  const started = useStartedCommand(props.started ?? null, input);
  if (started !== null) written(started);

  const write = (next: string) => {
    flow.reset();
    setText(next);
    if (next !== "") landings.clearLanded();
  };

  const runFirst = (next: Placement) => {
    setResume(split.command.trim());
    place(next);
  };
  const resumed =
    resume === null
      ? null
      : () => {
          setResume(null);
          place({ text: `${resume} `, caret: resume.length + 1 });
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
    runFirst,
    resume,
    resumed,
  };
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

/// On a phone a preview that opens comes into view. The bar moves to the top of the screen, and the
/// preview follows under it.
function useRevealedPreview(shown: boolean) {
  const section = useRef<HTMLElement>(null);
  const phone = useMediaQuery(PHONE_QUERY);
  const wasShown = useRef(shown);

  useEffect(() => {
    if (shown && !wasShown.current && phone)
      section.current?.scrollIntoView({ block: "start", behavior: "smooth" });
    wasShown.current = shown;
  }, [shown, phone]);

  return section;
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
  const section = useRevealedPreview(shown && parsed.action !== null);

  // A typed `then` keeps the first step before the box at once. The step plans in the background.
  useLayoutEffect(() => typedStep?.());

  return (
    <section
      ref={section}
      aria-label="Command"
      className="flex min-w-0 scroll-mt-[calc(3*var(--padding-xs)+var(--size-icon-sm)+2*var(--padding-sm)+var(--gap-xs))] flex-col gap-sm"
    >
      <EarlierSteps steps={command.earlier} onEditLast={editLast} />

      {props.surface !== undefined && (
        <p aria-hidden className="type-body-sm text-strong">
          {props.surface.label}
        </p>
      )}

      <CommandLine
        label={props.surface?.label}
        inputRef={command.input}
        text={command.text}
        parsed={parsed}
        context={context}
        flow={flow}
        history={command.history}
        placement={command.placement}
        placeholder={
          command.earlier.length > 0
            ? "Then what?"
            : (props.surface?.placeholder ?? "What do you want to do?")
        }
        commandEnd={command.split.command.length}
        stepNumber={chained ? command.earlier.length + 1 : null}
        onText={command.write}
        onPlace={command.placeStep}
        onEscape={onEscape}
        route={command.route}
        landed={
          command.landed !== null && command.text === "" && props.landedElsewhere !== true ? (
            <>
              <LandedCard
                landed={command.landed}
                context={context}
                xray={source !== null}
                onXRay={command.landed.definition === null ? null : toggleXRay}
              />
              <LandedLabels landed={command.landed} context={context} onLanded={props.onLanded} />
              <LabelWaitFollowUp
                landed={command.landed}
                context={context}
                onPlace={command.place}
              />
              {command.resume !== null && command.resumed !== null && (
                <ResumePrompt command={command.resume} onResume={command.resumed} />
              )}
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
              <UnlabeledLine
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

      {parsed.action !== null && <PublisherTie action={parsed.action} context={context} />}

      {parsed.action?.id === LABELS_ADD && props.onLabelsPage !== true && <PublicLabels />}

      {source !== null && <XRay source={source} wallet={props.wallet} onClose={closeXRay} />}

      {flow.phase === "draft" &&
        flow.preview.kind === "failed" &&
        flow.preview.runFirst !== null && (
          <RunFirstPrompt
            runFirst={flow.preview.runFirst}
            context={context}
            onRun={command.runFirst}
          />
        )}

      {parsed.action === null && <NotAllowedHint text={command.text} context={context} />}

      {parsed.action === null && props.surface !== undefined && (
        <>
          {props.surface.unmatched(command.text)}
          {props.surface.ideas(
            rank(actionsIn(context.offered, context.scope.kind), context),
            command.place,
            context
          )}
        </>
      )}

      {parsed.action === null && props.surface === undefined && (
        <ActionChips
          actions={rank(actionsIn(context.offered, context.scope.kind), context).filter(
            (action) => props.onLabelsPage !== true || action.id !== LABELS_ADD
          )}
          scope={props.scope}
          offered={context.offered}
          onStart={(action) => command.place(commandAt(action))}
        />
      )}
    </section>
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
      {more && (
        <p className="type-body-xs text-subtle">
          <Link href="#scope">Allow more on the Scope page</Link>
        </p>
      )}
    </div>
  );
}
