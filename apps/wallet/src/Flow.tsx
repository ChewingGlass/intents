// One command's signing: the preview of the text the owner signs, and the signing itself. The
// page verifies the command's canonical text and renders its guarantees before signing.

import type { Answer, InterfaceDefinition } from "@sdp/intents-client/service";
import type { CommandContext } from "@sdp/intents-command/context";
import { type Fit, fitOf, needsFit, problemAfterFit } from "@sdp/intents-command/fill/fit";
import { lookupsOf, lookupsWanted } from "@sdp/intents-command/fill/lookup-reads";
import { type Matches, type MatchesCall, prepare } from "@sdp/intents-command/fill/prepare";
import { probesOf, probesWanted } from "@sdp/intents-command/fill/probe-reads";
import { quotedFit, quotesOf, quotesWanted } from "@sdp/intents-command/fill/quote-reads";
import type { NewKey } from "@sdp/intents-command/fill/service";
import { type Lookups, lookupKey, NO_LOOKUPS } from "@sdp/intents-command/lookups";
import type { Holding } from "@sdp/intents-command/model/holdings";
import type { Parsed } from "@sdp/intents-command/parse";
import { type Probes, probeKey } from "@sdp/intents-command/probes";
import { checked, isComplete } from "@sdp/intents-command/problems";
import { NO_QUOTES, type Quotes, quoteKey } from "@sdp/intents-command/quotes";
import { keepPreviousData, useMutation, useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { bookFingerprint, sendingSignedWithBook } from "@/devnet/book-change";
import { commandService } from "@/devnet/command-service";
import { type ExplorerLink, explorerLinks } from "@/devnet/config";
import { rememberCreated } from "@/devnet/created";
import { describeUnknown, failedTransaction } from "@/devnet/errors";
import { type Planned, plan, type Ran, run } from "@/devnet/intent";
import { useLane } from "@/devnet/lanes";
import { signOwnerText } from "@/devnet/owner";
import { useDebounced } from "@/devnet/queries";
import { useSession } from "@/devnet/session-context";
import { type LandedAmount, landedAmount, type Movement } from "@/model/movements";
import { inputAddresses } from "@/names";
import { type Landed, landedOnDevnet } from "./data";

/// How long the command must rest before the page asks the service for a plan.
const PLAN_DEBOUNCE_MS = 500;
/// A plan's text stays valid for minutes, so a planned preview holds for this long.
const PLAN_FRESH_MS = 30_000;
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
      guarantees: string[];
      /// What the acting address gives and gets, by the interface's flow checks.
      movements: Movement[];
      decimals: Map<string, number>;
      matched: MatchesCall;
      bookAtPlan: string;
    }
  | { kind: "failed"; message: string; links: ExplorerLink[] };

export type ReadyPreview = Extract<Preview, { kind: "ready" }>;

/// What the X-ray of a landed command reads besides its preview.
export interface LandedRun {
  /// The owner's signature of the text, which `continue` sent.
  textSignature: string;
  /// The service's last answer.
  answer: Answer;
}

/// A command that landed, as the card under the box shows it.
export interface LandedCommand {
  display: string;
  signature: string;
  promises: number;
  /// What the acting address held when the owner signed. The card compares the refresh with it.
  before: Holding[];
  /// Each inflow for which the landed outputs report the amount received.
  received: { movement: Movement; amount: LandedAmount }[];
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
      newKeys: NewKey[];
      decimals: Map<string, number>;
      matched: MatchesCall;
      matches: Matches;
      bookAtPlan: string;
    };

function usePlanning(parsed: Parsed, context: CommandContext, draft: boolean) {
  const session = useSession();
  const lane = useLane();
  const key = fingerprint(parsed);
  const settled = useDebounced(key, PLAN_DEBOUNCE_MS) === key;
  const complete = parsed.action !== null && isComplete(checked(parsed, context));
  const bookAtPlan = bookFingerprint(context.wallet.book);

  const planned = useQuery({
    queryKey: ["plan", session.bunker.vault, lane, key, bookAtPlan],
    queryFn: async (): Promise<Planning> => {
      const prepared = await prepare(
        parsed,
        context,
        commandService,
        session.bunker.relay.feePayer
      );
      if (prepared.kind === "problem") return prepared;
      if (lane === null)
        return { kind: "problem", key: "", message: "No lane is free.", matches: prepared.matches };

      const acting = {
        bunker: session.bunker.bunker,
        vaultIndex: session.bunker.vaultIndex,
        vault: session.bunker.vault,
        lane,
        owner: session.owner.address,
        relay: session.bunker.relay,
      };
      const { newKeys, decimals, matched } = prepared.prepared;
      const answer = await plan(prepared.prepared.intent, acting, newKeys);
      const { matches } = prepared;
      return { kind: "ready", planned: answer, newKeys, decimals, matched, matches, bookAtPlan };
    },
    enabled: draft && complete && settled && lane !== null,
    staleTime: PLAN_FRESH_MS,
    gcTime: 0,
    retry: false,
  });

  return { planned, complete, settled, key };
}

/// The fit of a command that no implementation applies to, kept by the command's values.
function useFit(parsed: Parsed, context: CommandContext, planning: ReturnType<typeof usePlanning>) {
  const session = useSession();
  const data = planning.planned.data;
  const wanted = data?.kind === "problem" && needsFit(parsed, data);
  const found = useQuery({
    queryKey: ["fit", planning.key],
    queryFn: () => fitOf(parsed, context, commandService, session.bunker.relay.feePayer),
    enabled: wanted,
    staleTime: FIT_FRESH_MS,
    retry: false,
  });

  return { wanted, found };
}

function useQuotes(parsed: Parsed, context: CommandContext, draft: boolean): Quotes {
  const session = useSession();
  const key = quoteKey(parsed.action, parsed.values, parsed.acting.address);
  const settled = useDebounced(key, PLAN_DEBOUNCE_MS) === key;
  const wanted = draft && quotesWanted(parsed, context);
  const found = useQuery({
    queryKey: ["quotes", session.bunker.vault, key],
    queryFn: () => quotesOf(parsed, context, commandService, session.bunker.relay.feePayer),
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
    queryKey: ["lookups", session.bunker.vault, key],
    queryFn: () => lookupsOf(parsed, context, commandService, session.bunker.relay.feePayer),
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
    queryKey: ["probes", session.bunker.vault, key],
    queryFn: () => probesOf(parsed, context, commandService, session.bunker.relay.feePayer),
    enabled: wanted && settled,
    staleTime: LOOKUP_FRESH_MS,
    retry: false,
  });

  return found.data ?? null;
}

function failedPreview(error: unknown): Preview {
  return {
    kind: "failed",
    message: describeUnknown(error),
    links: explorerLinks(failedTransaction(error)),
  };
}

function previewOf(
  planning: ReturnType<typeof usePlanning>,
  fitting: ReturnType<typeof useFit>,
  parsed: Parsed
): Preview {
  const { planned, complete, settled } = planning;
  if (!complete) return { kind: "incomplete" };
  if (planned.isError) return failedPreview(planned.error);
  if (!settled || planned.data === undefined) return { kind: "planning" };

  const { data } = planned;
  const fit = fitting.wanted ? fitting.found : null;
  if (data.kind === "problem" && fit?.isPending) return { kind: "planning" };
  if (data.kind === "problem") {
    const problem = fit?.data === undefined ? data : problemAfterFit(parsed, fit.data, data);
    return { kind: "problem", key: problem.key, message: problem.message };
  }

  const guarantees = data.planned.text.guarantees.flat();
  const reviewed = data.planned.authorization.execution;
  const movements: Movement[] = (reviewed?.movements ?? []).map((movement) => ({
    direction: movement.direction,
    condition: movement.condition,
    mintReference: movement.mintReference,
    mint: movement.mint,
    bound: { kind: "units", units: BigInt(movement.amount) },
  }));
  const { newKeys, decimals, matched, bookAtPlan } = data;
  return {
    kind: "ready",
    planned: data.planned,
    newKeys,
    guarantees,
    movements,
    decimals,
    matched,
    bookAtPlan,
  };
}

interface Signing {
  ready: ReadyPreview;
  before: Holding[];
  definition: InterfaceDefinition | null;
}

function landedCommand(signing: Signing, ran: Ran, textSignature: string): LandedCommand {
  const { ready, definition } = signing;
  const { outputs, answer } = ran;
  const received = ready.movements.flatMap((movement) => {
    const amount =
      definition === null || outputs === null || movement.direction !== "gets"
        ? null
        : landedAmount(movement, definition, outputs);
    return amount === null ? [] : [{ movement, amount }];
  });

  return {
    display: ready.planned.text.display.join("; "),
    signature: ran.signatures.at(-1) ?? "",
    promises: ready.guarantees.length,
    before: signing.before,
    received,
    decimals: ready.decimals,
    addresses: inputAddresses(ready.planned.intent.inputs),
    signed: ready,
    definition,
    run: { textSignature, answer },
  };
}

/// The owner signs the text, then the relay sends the transactions. The owner's signature moves the
/// phase from signing to landing.
function useSigning(onLanded: (landed: Landed, command: LandedCommand) => void) {
  const session = useSession();
  const [textSigned, setTextSigned] = useState(false);

  const signing = useMutation({
    mutationFn: async (signed: Signing) => {
      const { ready } = signed;
      setTextSigned(false);
      const textSignature = await signOwnerText(
        session.owner,
        ready.planned.authorization,
        session.bunker.bunker
      );
      setTextSigned(true);
      const ran = await sendingSignedWithBook(session.bunker.vault, ready.bookAtPlan, () =>
        run(ready.planned, textSignature, ready.newKeys)
      );
      const created = ready.newKeys.map((key) => key.address);
      rememberCreated(session.bunker.vault, created);

      return landedCommand(signed, ran, textSignature.signature);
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

  return { signing, phase };
}

export function useFlow(
  parsed: Parsed,
  context: CommandContext,
  onLanded: (landed: Landed, command: LandedCommand) => void
): Flow {
  const { signing, phase } = useSigning(onLanded);
  const planning = usePlanning(parsed, context, phase === "draft");
  const fitting = useFit(parsed, context, planning);
  const preview = previewOf(planning, fitting, parsed);
  const quotes = useQuotes(parsed, context, phase === "draft");
  // The quotes fit an open option before the plan can run, because a quote needs an implementation.
  const fit = fitting.wanted ? fitting.found.data : quotedFit(parsed, quotes);
  const lookups = useLookups(parsed, context, phase === "draft");
  const probes = useProbes(parsed, context, phase === "draft");

  return {
    phase,
    preview: signing.isError ? failedPreview(signing.error) : preview,
    matches: planning.planned.data?.matches ?? EMPTY_MATCHES,
    fit: fit === undefined ? null : { command: planning.key, fit },
    quotes,
    lookups,
    probes,
    signature: signing.data?.signature,
    sign: () => {
      if (preview.kind !== "ready" || phase !== "draft") return false;

      const definition = parsed.action?.definition ?? null;
      signing.mutate({ ready: preview, before: parsed.acting.holdings, definition });
      return true;
    },
    reset: () => {
      if (signing.isError || signing.isSuccess) signing.reset();
    },
  };
}
