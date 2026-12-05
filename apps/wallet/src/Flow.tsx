// One command's signing: the preview of the text the owner signs, and the signing itself. The
// service plans the text and renders the guarantees, so the page renders nothing of its own.

import type { Answer, InterfaceDefinition, TextStep } from "@sdp/intents-client/service";
import { useMutation, useQuery } from "@tanstack/react-query";
import { useState } from "react";

import type { CommandContext } from "@/command/context";
import type { Parsed } from "@/command/parse";
import { checked, isComplete } from "@/command/problems";
import { rememberCreated } from "@/devnet/created";
import { describeUnknown } from "@/devnet/errors";
import { type Planned, plan, type Ran, run } from "@/devnet/intent";
import { useLane } from "@/devnet/lanes";
import { signOwnerText } from "@/devnet/owner";
import { useDebounced } from "@/devnet/queries";
import type { NewKey } from "@/devnet/send";
import { useSession } from "@/devnet/session-context";
import { type Matches, type MatchesCall, prepare } from "@/fill/prepare";
import { type LandedAmount, landedAmount, type Movement, movementsOf } from "@/model/movements";
import { inputAddresses } from "@/names";
import type { Holding } from "@/tokens";
import { type Landed, landedOnDevnet } from "./data";

/// How long the command must rest before the page asks the service for a plan.
const PLAN_DEBOUNCE_MS = 500;
/// A plan's text stays valid for minutes, so a planned preview holds for this long.
const PLAN_FRESH_MS = 30_000;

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
    }
  | { kind: "failed"; message: string };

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

type Planning =
  | { kind: "problem"; key: string; message: string; matches: Matches }
  | {
      kind: "ready";
      planned: Planned;
      newKeys: NewKey[];
      decimals: Map<string, number>;
      matched: MatchesCall;
      matches: Matches;
    };

function usePlanning(parsed: Parsed, context: CommandContext, draft: boolean) {
  const session = useSession();
  const lane = useLane();
  const key = fingerprint(parsed);
  const settled = useDebounced(key, PLAN_DEBOUNCE_MS) === key;
  const complete = parsed.action !== null && isComplete(checked(parsed, context));

  const planned = useQuery({
    queryKey: ["plan", session.bunker.vault, lane, key],
    queryFn: async (): Promise<Planning> => {
      const prepared = await prepare(parsed, context, session.bunker.relay.feePayer);
      if (prepared.kind === "problem") return prepared;
      if (lane === null)
        return { kind: "problem", key: "", message: "No lane is free.", matches: prepared.matches };

      const acting = { vault: session.bunker.vault, lane };
      const answer = await plan(prepared.prepared.intent, acting);
      const { newKeys, decimals, matched } = prepared.prepared;
      const { matches } = prepared;
      return { kind: "ready", planned: answer, newKeys, decimals, matched, matches };
    },
    enabled: draft && complete && settled && lane !== null,
    staleTime: PLAN_FRESH_MS,
    gcTime: 0,
    retry: false,
  });

  return { planned, complete, settled };
}

function previewOf(planning: ReturnType<typeof usePlanning>, parsed: Parsed): Preview {
  const { planned, complete, settled } = planning;
  if (!complete) return { kind: "incomplete" };
  if (planned.isError) return { kind: "failed", message: describeUnknown(planned.error) };
  if (!settled || planned.data === undefined) return { kind: "planning" };

  const { data } = planned;
  if (data.kind === "problem") return { kind: "problem", key: data.key, message: data.message };

  const guarantees = data.planned.text.guarantees.flat();
  const movements =
    parsed.action === null
      ? []
      : movementsOf(parsed.action.definition, data.planned.intent.inputs, parsed.acting.address);
  const { newKeys, decimals, matched } = data;
  return {
    kind: "ready",
    planned: data.planned,
    newKeys,
    guarantees,
    movements,
    decimals,
    matched,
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
      let textSignature = "";
      const signText = async (step: TextStep) => {
        textSignature = await signOwnerText(session.owner, step.text);
        setTextSigned(true);
        return textSignature;
      };
      const ran = await run(ready.planned, signText, ready.newKeys);
      const created = ready.newKeys.map((key) => key.address);
      rememberCreated(session.bunker.vault, created);

      return landedCommand(signed, ran, textSignature);
    },
    onSuccess: (command, signed) => {
      const kept = signed.ready.planned.text.keptOutputs ?? [];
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
  const preview = previewOf(planning, parsed);

  return {
    phase,
    preview: signing.isError
      ? { kind: "failed", message: describeUnknown(signing.error) }
      : preview,
    matches: planning.planned.data?.matches ?? EMPTY_MATCHES,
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
