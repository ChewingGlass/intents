// One command's signing: the preview of the text the owner signs, and the signing itself. The
// service plans the text and renders the guarantees, so the page renders nothing of its own.

import type { TextStep } from "@sdp/intents-client/service";
import { useMutation, useQuery } from "@tanstack/react-query";
import { useState } from "react";

import type { CommandContext } from "@/command/context";
import type { Parsed } from "@/command/parse";
import { checked, isComplete } from "@/command/problems";
import { rememberCreated } from "@/devnet/created";
import { describeUnknown } from "@/devnet/errors";
import { type Planned, plan, run } from "@/devnet/intent";
import { useLane } from "@/devnet/lanes";
import { signOwnerText } from "@/devnet/owner";
import { useDebounced } from "@/devnet/queries";
import type { NewKey } from "@/devnet/send";
import { useSession } from "@/devnet/session-context";
import { type Matches, prepare } from "@/fill/prepare";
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
  | { kind: "ready"; planned: Planned; newKeys: NewKey[]; guarantees: string[] }
  | { kind: "failed"; message: string };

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
  | { kind: "ready"; planned: Planned; newKeys: NewKey[]; matches: Matches };

function usePlanning(parsed: Parsed, context: CommandContext, draft: boolean) {
  const session = useSession();
  const lane = useLane();
  const key = fingerprint(parsed);
  const settled = useDebounced(key, PLAN_DEBOUNCE_MS) === key;
  const complete = parsed.action !== null && isComplete(checked(parsed, context));

  const planned = useQuery({
    queryKey: ["plan", session.bunker.vault, lane, key],
    queryFn: async (): Promise<Planning> => {
      const prepared = await prepare(parsed, context, session.payer.address);
      if (prepared.kind === "problem") return prepared;
      if (lane === null)
        return { kind: "problem", key: "", message: "No lane is free.", matches: prepared.matches };

      const acting = { vault: session.bunker.vault, lane };
      const lists = [...context.offered.lists.keys()];
      const answer = await plan(prepared.prepared.intent, session.payer, acting, lists);
      const { newKeys } = prepared.prepared;
      return { kind: "ready", planned: answer, newKeys, matches: prepared.matches };
    },
    enabled: draft && complete && settled && lane !== null,
    staleTime: PLAN_FRESH_MS,
    gcTime: 0,
    retry: false,
  });

  return { planned, complete, settled };
}

function previewOf(planning: ReturnType<typeof usePlanning>): Preview {
  const { planned, complete, settled } = planning;
  if (!complete) return { kind: "incomplete" };
  if (planned.isError) return { kind: "failed", message: describeUnknown(planned.error) };
  if (!settled || planned.data === undefined) return { kind: "planning" };

  const { data } = planned;
  if (data.kind === "problem") return { kind: "problem", key: data.key, message: data.message };

  const guarantees = data.planned.text.guarantees.flat();
  return { kind: "ready", planned: data.planned, newKeys: data.newKeys, guarantees };
}

/// The owner signs the text, then the page sends the transactions. The owner's signature moves the
/// phase from signing to landing.
function useSigning(onLanded: (landed: Landed) => void) {
  const session = useSession();
  const [textSigned, setTextSigned] = useState(false);

  const signing = useMutation({
    mutationFn: async (ready: Extract<Preview, { kind: "ready" }>) => {
      setTextSigned(false);
      const signText = async (step: TextStep) => {
        const signature = await signOwnerText(session.owner, step.text);
        setTextSigned(true);
        return signature;
      };
      const signatures = await run(ready.planned, signText, session.payer, ready.newKeys);
      const created = ready.newKeys.map((key) => key.address);
      rememberCreated(session.bunker.vault, created);

      return {
        signature: signatures.at(-1) ?? "",
        title: ready.planned.text.display.join("; "),
        kept: ready.planned.text.keptOutputs ?? [],
      };
    },
    onSuccess: (landed) => onLanded(landedOnDevnet(landed.title, landed.signature, landed.kept)),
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
  onLanded: (landed: Landed) => void
): Flow {
  const { signing, phase } = useSigning(onLanded);
  const planning = usePlanning(parsed, context, phase === "draft");
  const preview = previewOf(planning);

  return {
    phase,
    preview: signing.isError
      ? { kind: "failed", message: describeUnknown(signing.error) }
      : preview,
    matches: planning.planned.data?.matches ?? EMPTY_MATCHES,
    signature: signing.data?.signature,
    sign: () => {
      if (preview.kind !== "ready" || phase !== "draft") return false;

      signing.mutate(preview);
      return true;
    },
    reset: () => {
      if (signing.isError || signing.isSuccess) signing.reset();
    },
  };
}
