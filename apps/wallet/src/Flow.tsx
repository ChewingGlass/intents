import { RiCoinsFill, RiCoinsLine } from "@remixicon/react";
import type { TextStep } from "@sdp/intents-client/service";
import { Button } from "@solana/ui/button";
import { ChatEvent } from "@solana/ui/chat-event";
import { icon } from "@solana/ui/icon";
import { Link } from "@solana/ui/link";
import { useMutation, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { rememberCreated } from "@/devnet/created";
import { describeUnknown } from "@/devnet/errors";
import { guaranteesOf } from "@/devnet/guarantees";
import { type Planned, plan, run } from "@/devnet/intent";
import { useLane } from "@/devnet/lanes";
import { signOwnerText } from "@/devnet/owner";
import { useDebounced } from "@/devnet/queries";
import { intentFor } from "@/devnet/requests";
import type { NewKey } from "@/devnet/send";
import { useSession } from "@/devnet/session-context";
import { SentenceBuilder } from "./Composer";
import {
  type Action,
  type Landed,
  landedOnDevnet,
  type Slots,
  sentence,
  type WalletState,
} from "./data";
import { HowItWorks } from "./HowItWorks";
import { ACTION_ICONS } from "./icons";
import { problemsOf } from "./validate";

const CoinsIcon = icon(RiCoinsLine, RiCoinsFill);

/// How long the slots must rest before the page asks the service for a plan.
const PLAN_DEBOUNCE_MS = 500;
/// A plan's text stays valid for minutes, so a planned preview holds for this long.
const PLAN_FRESH_MS = 30_000;

export type Phase = "draft" | "signing" | "landing" | "done";

/// The text the owner will sign, as the service plans it for the slots.
export type Preview =
  | { kind: "incomplete" }
  | { kind: "unsupported" }
  | { kind: "planning" }
  | { kind: "ready"; planned: Planned; newKeys: NewKey[]; guarantees: string[] }
  | { kind: "failed"; message: string };

/// One action's signing: the preview of the text the owner signs, and the signing itself.
export interface Flow {
  phase: Phase;
  preview: Preview;
  signature: string | undefined;
  /** Signs once the preview is ready. Returns whether signing started. */
  sign: () => boolean;
  /** Forgets a failed or landed signing, so the slots can change. */
  reset: () => void;
}

interface FlowArgs {
  action: Action | null;
  slots: Slots;
  wallet: WalletState;
  onLanded: (landed: Landed) => void;
}

const EXPLORER = (signature: string) =>
  `https://explorer.solana.com/tx/${signature}?cluster=devnet`;

const hasProblems = (action: Action, slots: Slots, wallet: WalletState) =>
  Object.keys(problemsOf(action, slots, wallet)).length > 0;

/// The service's plan for complete slots, asked for again once the slots hold still.
function usePreview(args: FlowArgs, draft: boolean): Preview {
  const session = useSession();
  const lane = useLane();
  const { action, slots, wallet } = args;
  const settledKey = useDebounced(JSON.stringify(slots), PLAN_DEBOUNCE_MS);
  const settled = settledKey === JSON.stringify(slots) ? slots : null;
  const complete = action !== null && settled !== null && !hasProblems(action, settled, wallet);

  const planned = useQuery({
    queryKey: ["plan", session.bunker.vault, lane, action?.interface, settledKey],
    queryFn: async () => {
      const chosen =
        settled === null || action === null
          ? null
          : await intentFor(action, settled, wallet, session.payer);
      if (chosen === null || lane === null) return null;

      const planned = await plan(chosen.intent, session.payer, {
        vault: session.bunker.vault,
        lane,
      });
      const guarantees = await guaranteesOf(planned.intent, chosen.outputs, wallet);

      return { planned, newKeys: chosen.newKeys, guarantees };
    },
    enabled: draft && complete && lane !== null,
    staleTime: PLAN_FRESH_MS,
    gcTime: 0,
    retry: false,
  });

  if (!complete)
    return action === null || hasProblems(action, slots, wallet)
      ? { kind: "incomplete" }
      : { kind: "planning" };
  if (planned.isError) return { kind: "failed", message: describeUnknown(planned.error) };
  if (planned.data === undefined) return { kind: "planning" };
  if (planned.data === null) return { kind: "unsupported" };

  return { kind: "ready", ...planned.data };
}

/// Signing one planned request: the owner signs its text, then the page sends its transactions.
/// `phase` follows the mutation, and the owner's signature moves it from signing to landing. The
/// sentence is read when signing starts, so a later change to the wallet cannot change it.
function useSigning(onLanded: (landed: Landed) => void) {
  const session = useSession();
  const [textSigned, setTextSigned] = useState(false);

  const signing = useMutation({
    mutationFn: async (args: { ready: Extract<Preview, { kind: "ready" }>; said: string }) => {
      setTextSigned(false);
      const signText = async (step: TextStep) => {
        const signature = await signOwnerText(session.owner, step.text);
        setTextSigned(true);
        return signature;
      };
      const signatures = await run(args.ready.planned, signText, session.payer, args.ready.newKeys);
      rememberCreated(
        session.bunker.vault,
        args.ready.newKeys.map((key) => key.address)
      );

      return signatures.at(-1) ?? "";
    },
    onSuccess: (signature, args) => onLanded(landedOnDevnet(args.said, signature)),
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

export function useFlow(args: FlowArgs): Flow {
  const { signing, phase } = useSigning(args.onLanded);
  const planned = usePreview(args, phase === "draft");
  const { action } = args;

  return {
    phase,
    preview: signing.isError
      ? { kind: "failed", message: describeUnknown(signing.error) }
      : planned,
    signature: signing.data,
    sign: () => {
      if (planned.kind !== "ready" || action === null || phase !== "draft") return false;

      signing.mutate({ ready: planned, said: sentence(action, args.slots, args.wallet) });
      return true;
    },
    reset: () => {
      if (signing.isError || signing.isSuccess) signing.reset();
    },
  };
}

export interface FlowProps {
  action: Action;
  slots: Slots;
  flow: Flow;
  wallet: WalletState;
  developer: boolean;
  onSlots: (slots: Slots) => void;
  onClose: () => void;
}

/// One action, from its sentence to what landed. The slots are fixed once the owner signs.
export function ActionFlow(props: FlowProps) {
  const [howOpen, setHowOpen] = useState(false);
  const { action, slots, flow } = props;

  return (
    <div className="flex flex-col gap-lg">
      <SentenceBuilder
        action={action}
        slots={slots}
        wallet={props.wallet}
        icon={ACTION_ICONS[action.id]}
        developer={props.developer}
        phase={flow.phase}
        preview={flow.preview}
        onSlots={(next) => {
          flow.reset();
          props.onSlots(next);
        }}
        onSign={flow.sign}
        onCancel={props.onClose}
        onHow={() => setHowOpen(true)}
      />

      {flow.signature !== undefined && (
        <div className="flex flex-col gap-md">
          <ChatEvent.Root>
            <CoinsIcon aria-hidden />
            <ChatEvent.Text className="wrap-anywhere">
              {sentence(action, slots, props.wallet)}: landed on devnet
            </ChatEvent.Text>
            <Link href={EXPLORER(flow.signature)}>View on explorer</Link>
          </ChatEvent.Root>
          <Button variant="secondary" size="sm" className="self-start" onClick={props.onClose}>
            Done
          </Button>
        </div>
      )}

      <HowItWorks
        open={howOpen}
        onOpenChange={setHowOpen}
        action={action}
        wallet={props.wallet}
        preview={flow.preview}
      />
    </div>
  );
}
