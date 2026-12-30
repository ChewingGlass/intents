// One command's signing: the preview of the text the owner signs, and the signing itself. The
// page verifies the command's canonical text and renders its guarantees before signing.

import type { InterfaceDefinition } from "@intents/client/service";
import type { CommandContext } from "@intents/command/context";
import { type Fit, fitOf, needsFit, problemAfterFit } from "@intents/command/fill/fit";
import { lookupsOf, lookupsWanted } from "@intents/command/fill/lookup-reads";
import {
  type IntentRequest,
  type Matches,
  type MatchesCall,
  prepare,
} from "@intents/command/fill/prepare";
import { probesOf, probesWanted } from "@intents/command/fill/probe-reads";
import { quotedFit, quotesOf, quotesWanted } from "@intents/command/fill/quote-reads";
import type { NewKey } from "@intents/command/fill/service";
import { type Lookups, lookupKey, NO_LOOKUPS } from "@intents/command/lookups";
import { displayTitle } from "@intents/command/model/display-words";
import type { Holding } from "@intents/command/model/holdings";
import type { Parsed } from "@intents/command/parse";
import { type Probes, probeKey } from "@intents/command/probes";
import { checked, isComplete } from "@intents/command/problems";
import { commandQuoteKey, NO_QUOTES, type Quotes } from "@intents/command/quotes";
import type { RunFirst } from "@intents/command/run-first";
import { keepPreviousData, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { bookFingerprint, sendingSignedWithBook } from "@/devnet/book-change";
import { commandService } from "@/devnet/command-service";
import { type ExplorerLink, explorerLinks } from "@/devnet/config";
import { rememberCreated } from "@/devnet/created";
import {
  DevnetError,
  describeUnknown,
  failedTransaction,
  isPreviewExpired,
  runFirstOf,
} from "@/devnet/errors";
import { guardScheduleKey } from "@/devnet/guard-schedule";
import { type Planned, planIntents, type Ran, run, signPlanned } from "@/devnet/intent";
import { useDebounced } from "@/devnet/queries";
import { afterScopeText } from "@/devnet/scope-landing";
import { useSession } from "@/devnet/session-context";
import { actionDisplay } from "@/model/action-display";
import {
  type MeasuredAmount,
  type Movement,
  movementsOf,
  withPlannedMints,
} from "@/model/movements";
import { planSizeAdvice } from "@/model/plan-size";
import { guaranteeCount, type PlanStep } from "@/model/plan-steps";
import { canSign, changedLines, type Validity } from "@/model/validity";
import { heldBackNotice, rememberSigned } from "@/model/version-notices";
import { inputAddresses } from "@/names";
import { type Landed, landedOnDevnet } from "./data";
import { addedHoldings, type EarlierStep } from "./earlier-steps";
import { useKeptRefusal } from "./kept-refusal";
import { useValidity } from "./Validity";

/// How long the command must rest before the page asks the service for a plan.
const PLAN_DEBOUNCE_MS = 500;
/// A plan's text stays valid for minutes, so a planned preview holds for this long.
const PLAN_FRESH_MS = 30_000;
/// A refusal can depend on the chain, such as a time lock or an empty vault, so the page plans the
/// same command again.
const REFUSED_PLAN_RETRY_MS = 10_000;
/// Which choices fit a command changes only when the registry or the chain changes.
export const FIT_FRESH_MS = 60_000;
/// A quote moves with the market, so the page reads it again this often.
const QUOTE_FRESH_MS = 15_000;
/// What a lookup finds, such as a vault's asset and share mint, changes only when the vault changes.
const LOOKUP_FRESH_MS = 60_000;

export type Phase = "draft" | "signing" | "landing" | "done";

/// The text the owner will sign, as the service plans it. `problem` names the slot it is about.
export type Preview =
  | { kind: "incomplete" }
  | { kind: "planning" }
  | { kind: "problem"; key: string; message: string }
  | {
      kind: "ready";
      planned: Planned;
      newKeys: NewKey[];
      /// The plan's steps in order. The last one is the command in the box.
      steps: PlanStep[];
      decimals: Map<string, number>;
      /// An empty holding of each token that a step of the plan adds and the vault lacks.
      added: Holding[];
      matched: MatchesCall;
      bookAtPlan: string;
    }
  | { kind: "failed"; message: string; links: ExplorerLink[]; runFirst: RunFirst | null };

export type ReadyPreview = Extract<Preview, { kind: "ready" }>;

/// What the X-ray of a landed command reads besides its preview.
export interface LandedRun {
  /// The owner's signature of the text, which `continue` sent.
  textSignature: string;
  /// The service's answer to the submit.
  answer: Record<string, unknown>;
}

/// A command that landed, as the card under the box shows it.
export interface LandedCommand {
  display: string;
  signature: string;
  promises: number;
  /// What the acting address held when the owner signed. The card compares the refresh with it.
  before: Holding[];
  /// Each inflow for which the measured outputs report the amount received. A Vector submit reports no
  /// outputs, so the list is empty.
  received: { step: number; movement: Movement; amount: MeasuredAmount }[];
  decimals: Map<string, number>;
  /// The addresses among the intent's inputs, which the display writes short.
  addresses: string[];
  /// The preview that the owner signed, its interface, and the run, for the X-ray.
  signed: ReadyPreview;
  definition: InterfaceDefinition | null;
  run: LandedRun;
}

export interface Flow {
  phase: Phase;
  preview: Preview;
  /// The implementations that the service found to apply, by the interface's id.
  matches: Matches;
  /// The optional input that fits the command, once the wallet tried its choices.
  fit: FoundFit | null;
  /// The quotes of the bounds that the person states. A new command keeps the last quotes, which
  /// are then out of date, until its own quotes arrive.
  quotes: Quotes;
  /// What the lookup reads found. Like the quotes, a new command keeps the last ones until its own
  /// arrive.
  lookups: Lookups;
  /// The probe cache with this command's probes added, once they answered (`probes.ts`).
  probes: Probes | null;
  signature: string | undefined;
  /// Why the owner's wallet did not sign. The preview stays ready, so the owner can sign it again.
  signingFailure: string | null;
  /// How long the preview stays valid, or null while there is no ready preview.
  validity: Validity | null;
  /// The lines that the last refresh changed, or null when the preview was not refreshed.
  changes: string[] | null;
  /** Prepares the same command again. The owner reads the new text before signing it. */
  refresh: () => void;
  /** Signs once the preview is ready. Returns whether signing started. */
  sign: () => boolean;
  /** Forgets a failed or landed signing, so the command can change. */
  reset: () => void;
}

/// What picks the plan: the action, its values, each nested command's, and who acts.
function fingerprint(parsed: Parsed): string {
  const nested = parsed.nested === null ? null : fingerprint(parsed.nested.parsed);
  return JSON.stringify([parsed.action?.id ?? null, parsed.values, nested, parsed.acting.address]);
}

const EMPTY_MATCHES: Matches = new Map();

/// A fit and the fingerprint of the command that it fits.
export interface FoundFit {
  command: string;
  fit: Fit;
}

type Planning =
  | { kind: "problem"; key: string; message: string; matches: Matches }
  | {
      kind: "ready";
      planned: Planned;
      /// The intent of the command in the box, which is the last one of the plan.
      intent: IntentRequest;
      newKeys: NewKey[];
      decimals: Map<string, number>;
      added: Holding[];
      matched: MatchesCall;
      matches: Matches;
      bookAtPlan: string;
    };

/// Plans the command after the earlier steps, so one text and one signature cover the whole plan.
function usePlanning(
  parsed: Parsed,
  context: CommandContext,
  previous: ReadyPreview | undefined,
  draft: boolean
) {
  const session = useSession();
  const key = JSON.stringify([previous?.planned.intents ?? [], fingerprint(parsed)]);
  const settled = useDebounced(key, PLAN_DEBOUNCE_MS) === key;
  const complete = parsed.action !== null && isComplete(checked(parsed, context));
  const bookAtPlan = bookFingerprint(context.wallet.book);

  const planned = useQuery({
    queryKey: ["plan", session.wallet.address, key, bookAtPlan],
    queryFn: async (): Promise<Planning> => {
      const prepared = await prepare(parsed, context, commandService, session.owner.address);
      if (prepared.kind === "problem") return prepared;

      const { intent, matched } = prepared.prepared;
      const intents = [...(previous?.planned.intents ?? []), intent];
      const newKeys = [...(previous?.newKeys ?? []), ...prepared.prepared.newKeys];
      const reported = new Map([...(previous?.decimals ?? []), ...prepared.prepared.decimals]);
      const definition = parsed.action?.definition;
      const answer = await planIntents(intents, session, newKeys);
      const measuredMints = answer.preview.measuredMints.at(-1);
      const own =
        definition == null
          ? []
          : await addedHoldings(
              { definition, inputs: intent.inputs, measuredMints },
              context.wallet.holdings,
              context.offered
            );
      const added = [...(previous?.added ?? []), ...own];
      const decimals = new Map([
        ...reported,
        ...added.map((holding): [string, number] => [holding.mint, holding.decimals]),
      ]);

      return {
        kind: "ready",
        planned: answer,
        intent,
        newKeys,
        decimals,
        added,
        matched,
        matches: prepared.matches,
        bookAtPlan,
      };
    },
    enabled: draft && complete && settled,
    staleTime: PLAN_FRESH_MS,
    refetchInterval: ({ state }) =>
      state.status === "error" || state.data?.kind === "problem" ? REFUSED_PLAN_RETRY_MS : false,
    gcTime: 0,
    retry: false,
  });

  const refusal = useKeptRefusal(planned, key);

  return { planned, refusal, complete, settled, key };
}

/// The fit of a command that no implementation applies to, kept by the command's values.
function useFit(parsed: Parsed, context: CommandContext, planning: ReturnType<typeof usePlanning>) {
  const session = useSession();
  const data = planning.planned.data;
  const wanted = data?.kind === "problem" && needsFit(parsed, data);
  const found = useQuery({
    queryKey: ["fit", planning.key],
    queryFn: () => fitOf(parsed, context, commandService, session.owner.address),
    enabled: wanted,
    staleTime: FIT_FRESH_MS,
    retry: false,
  });

  return { wanted, found };
}

function useQuotes(parsed: Parsed, context: CommandContext, draft: boolean): Quotes {
  const session = useSession();
  const key = commandQuoteKey(parsed);
  const settled = useDebounced(key, PLAN_DEBOUNCE_MS) === key;
  const wanted = draft && quotesWanted(parsed, context);
  const found = useQuery({
    queryKey: ["quotes", session.wallet.vault, key],
    queryFn: () => quotesOf(parsed, context, commandService, session.owner.address),
    enabled: wanted && settled,
    staleTime: QUOTE_FRESH_MS,
    refetchInterval: QUOTE_FRESH_MS,
    placeholderData: keepPreviousData,
    retry: false,
  });

  return wanted ? (found.data ?? NO_QUOTES) : NO_QUOTES;
}

function useLookups(parsed: Parsed, context: CommandContext, draft: boolean): Lookups {
  const session = useSession();
  const key = lookupKey(parsed.action, parsed.values, parsed.acting.address);
  const settled = useDebounced(key, PLAN_DEBOUNCE_MS) === key;
  const wanted = draft && lookupsWanted(parsed, context);
  const found = useQuery({
    queryKey: ["lookups", session.wallet.vault, key],
    queryFn: () => lookupsOf(parsed, context, commandService, session.owner.address),
    enabled: wanted && settled,
    staleTime: LOOKUP_FRESH_MS,
    placeholderData: keepPreviousData,
    retry: false,
  });

  return wanted ? (found.data ?? NO_LOOKUPS) : NO_LOOKUPS;
}

/// The probes that the command wants and the cache lacks, once the command rests. The answer is the
/// whole cache with them added, which the page keeps for every later command.
function useProbes(parsed: Parsed, context: CommandContext, draft: boolean): Probes | null {
  const session = useSession();
  const key = probeKey(parsed);
  const settled = useDebounced(key, PLAN_DEBOUNCE_MS) === key;
  const wanted = draft && probesWanted(parsed, context);
  const found = useQuery({
    queryKey: ["probes", session.wallet.vault, key],
    queryFn: () => probesOf(parsed, context, commandService, session.owner.address),
    enabled: wanted && settled,
    staleTime: LOOKUP_FRESH_MS,
    retry: false,
  });

  return found.data ?? null;
}

/// A failed transaction that ran a version the minimum holds back also says so, because a newer
/// version can be the fix.
function failedPreview(error: unknown, ran?: Planned): Extract<Preview, { kind: "failed" }> {
  const heldBack = (ran?.preview.heldBack ?? []).map(heldBackNotice);
  const runFirst = runFirstOf(error);
  // The prompt under the bar names the action, so the message keeps the builder's own sentence.
  const said = runFirst !== null && error instanceof DevnetError ? refusalMessage(error) : null;

  return {
    kind: "failed",
    message: [said ?? describeUnknown(error), ...heldBack].join(" "),
    links: explorerLinks(failedTransaction(error)),
    runFirst,
  };
}

const refusalMessage = (error: DevnetError): string | null =>
  error.failure.kind === "service" ? (error.failure.refusal?.message ?? null) : null;

/// The steps of the plan. The earlier steps keep their movements, and the command in the box adds its
/// own, with the mints that the plan states for its measured outputs.
function stepsOf(
  data: Extract<Planning, { kind: "ready" }>,
  parsed: Parsed,
  previous: ReadyPreview | undefined
): PlanStep[] {
  const earlier = previous?.steps ?? [];
  const definition = parsed.action?.definition ?? null;
  // A text that starts a wait moves nothing. The action moves its tokens when it runs later.
  const own =
    definition === null || data.planned.delayed !== undefined
      ? []
      : withPlannedMints(
          movementsOf(definition, data.intent.inputs, parsed.acting.address),
          definition,
          data.planned.preview.measuredMints.at(-1) ?? []
        );

  return data.planned.text.guarantees.map((guarantees, position) => ({
    guarantees,
    movements: earlier[position]?.movements ?? own,
  }));
}

function previewOf(
  planning: ReturnType<typeof usePlanning>,
  fitting: ReturnType<typeof useFit>,
  parsed: Parsed,
  previous: ReadyPreview | undefined
): Preview {
  const { planned, refusal, complete, settled } = planning;
  if (!complete) return { kind: "incomplete" };
  if (refusal !== null) {
    const failed = failedPreview(refusal.error);
    const steps = (previous?.planned.intents.length ?? 0) + 1;
    return { ...failed, message: planSizeAdvice(failed.message, steps) };
  }
  if (!settled || planned.data === undefined) return { kind: "planning" };

  const { data } = planned;
  const fit = fitting.wanted ? fitting.found : null;
  if (data.kind === "problem" && fit?.isPending) return { kind: "planning" };
  if (data.kind === "problem") {
    const problem = fit?.data === undefined ? data : problemAfterFit(parsed, fit.data, data);
    return { kind: "problem", key: problem.key, message: problem.message };
  }

  const { newKeys, decimals, added, matched, bookAtPlan } = data;
  return {
    kind: "ready",
    planned: data.planned,
    newKeys,
    steps: stepsOf(data, parsed, previous),
    decimals,
    added,
    matched,
    bookAtPlan,
  };
}

interface Signing {
  ready: ReadyPreview;
  before: Holding[];
  definition: InterfaceDefinition | null;
}

/// The display of the action whose wait the text starts, or `null` for any other text.
function waitingDisplay({ ready, definition }: Signing): string | null {
  const inputs = ready.planned.delayed?.intents.at(-1)?.inputs;

  return definition === null || inputs === undefined
    ? null
    : displayTitle([actionDisplay(definition, inputs)]);
}

function landedDisplay(signing: Signing): string {
  const waiting = waitingDisplay(signing);

  return waiting === null
    ? displayTitle(signing.ready.planned.text.display)
    : `Waiting: ${waiting}`;
}

function landedCommand(signing: Signing, ran: Ran): LandedCommand {
  const { ready, definition } = signing;
  const { answer } = ran;
  return {
    display: landedDisplay(signing),
    signature: ran.signatures.at(-1) ?? "",
    promises: guaranteeCount(ready.steps),
    before: signing.before,
    received: [],
    decimals: ready.decimals,
    addresses: ready.planned.intents.flatMap(({ inputs }) => inputAddresses(inputs)),
    signed: ready,
    definition,
    run: { textSignature: ran.textSignature, answer },
  };
}

/// The owner signs the text, then the relay sends the transactions. The owner's signature moves the
/// phase from signing to landing.
function useSigning(onLanded: (landed: Landed, command: LandedCommand) => void) {
  const session = useSession();
  const queryClient = useQueryClient();
  const [textSigned, setTextSigned] = useState(false);

  const signing = useMutation({
    mutationFn: async (signed: Signing) => {
      const { ready } = signed;
      setTextSigned(false);
      const signature = await signPlanned(ready.planned, session);
      rememberSigned(ready.planned.preview);
      setTextSigned(true);
      const ran = await sendingSignedWithBook(session.wallet.vault, ready.bookAtPlan, () =>
        run(ready.planned, session, signature, ready.newKeys)
      );
      const created = ready.newKeys.map((key) => key.address);
      rememberCreated(session.wallet.vault, created);
      await afterScopeText(ready.planned, session, queryClient);
      void queryClient.invalidateQueries({ queryKey: guardScheduleKey(session.wallet.vault) });

      return landedCommand(signed, ran);
    },
    onSuccess: (command, signed) => {
      const kept = signed.ready.planned.text.keptOutputs;
      onLanded(landedOnDevnet(command.display, command.signature, kept), command);
    },
  });

  const phase: Phase = signing.isSuccess
    ? "done"
    : signing.isPending
      ? textSigned
        ? "landing"
        : "signing"
      : "draft";

  return { signing, phase, textSigned };
}

/// The preview that a refresh replaces, to show what the new one changed.
interface Refreshed {
  command: string;
  text: string;
  expiresAt: number;
}

/// What the command in the box shows while the step before it has no plan: a plan that is coming,
/// or nothing when that step failed.
function previewBehind(step: EarlierStep): Preview {
  switch (step.kind) {
    case "planning":
      return { kind: "planning" };
    case "planned":
    case "failed":
      return { kind: "incomplete" };
    default:
      return step satisfies never;
  }
}

export function useFlow(
  parsed: Parsed,
  context: CommandContext,
  earlier: readonly EarlierStep[],
  onLanded: (landed: Landed, command: LandedCommand) => void
): Flow {
  const { signing, phase, textSigned } = useSigning(onLanded);
  const last = earlier.at(-1);
  const previous = last?.kind === "planned" ? last.ready : undefined;
  const behind = last !== undefined && last.kind !== "planned";
  const reading = phase === "draft" && !behind;
  const planning = usePlanning(parsed, context, previous, reading);
  const fitting = useFit(parsed, context, planning);
  const planned = previewOf(planning, fitting, parsed, previous);
  const preview = behind && planned.kind !== "incomplete" ? previewBehind(last) : planned;
  const quotes = useQuotes(parsed, context, reading);
  // The quotes fit an open option before the plan can run, because a quote needs an implementation.
  const fit = fitting.wanted ? fitting.found.data : quotedFit(parsed, quotes);
  const lookups = useLookups(parsed, context, reading);
  const probes = useProbes(parsed, context, reading);

  const [refreshed, setRefreshed] = useState<Refreshed | null>(null);
  const ready = preview.kind === "ready" ? preview : null;
  const lapsed = signing.isError && isPreviewExpired(signing.error);
  const refreshing =
    refreshed?.command === planning.key && planning.planned.isFetching && ready !== null;
  const failed = signing.isError && !lapsed;
  const validity = useValidity(ready?.planned.serviceChosen.expiresAt ?? null, {
    refreshing,
    lateSignature: lapsed,
  });
  const arrived =
    refreshed?.command === planning.key &&
    ready !== null &&
    ready.planned.serviceChosen.expiresAt !== refreshed.expiresAt;

  return {
    phase,
    preview:
      failed && textSigned
        ? failedPreview(signing.error, signing.variables?.ready.planned)
        : preview,
    matches: planning.planned.data?.matches ?? EMPTY_MATCHES,
    fit: fit === undefined ? null : { command: planning.key, fit },
    quotes,
    lookups,
    probes,
    signature: signing.data?.signature,
    signingFailure: failed && !textSigned ? describeUnknown(signing.error) : null,
    validity,
    changes: arrived ? changedLines(refreshed.text, ready.planned.text.text) : null,
    refresh: () => {
      if (ready === null || refreshing) return;

      setRefreshed({
        command: planning.key,
        text: ready.planned.text.text,
        expiresAt: ready.planned.serviceChosen.expiresAt,
      });
      signing.reset();
      void planning.planned.refetch();
    },
    sign: () => {
      if (preview.kind !== "ready" || phase !== "draft") return false;
      if (validity === null || !canSign(validity)) return false;

      const definition = parsed.action?.definition ?? null;
      signing.mutate({ ready: preview, before: parsed.acting.holdings, definition });
      return true;
    },
    reset: () => {
      setRefreshed(null);
      if (signing.isError || signing.isSuccess) signing.reset();
    },
  };
}
