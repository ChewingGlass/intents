import { RiCoinsFill, RiCoinsLine } from "@remixicon/react";
import type { TextStep } from "@sdp/intents-client/service";
import { Button } from "@solana/ui/button";
import { ChatEvent } from "@solana/ui/chat-event";
import { icon } from "@solana/ui/icon";
import { Link } from "@solana/ui/link";
import { useMutation, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { describeUnknown } from "@/devnet/errors";
import { guaranteesOf } from "@/devnet/guarantees";
import { type Planned, plan, run } from "@/devnet/intent";
import { useLane } from "@/devnet/lanes";
import { signOwnerText } from "@/devnet/owner";
import { useDebounced } from "@/devnet/queries";
import { intentFor, runsOnDevnet } from "@/devnet/requests";
import type { NewKey } from "@/devnet/send";
import { useSession } from "@/devnet/session-context";
import { short } from "./addresses";
import { SentenceBuilder } from "./Composer";
import type { Completion } from "./completions";
import { EMPTY_SLOTS, type Landed, type Slots, sentence, type WalletState } from "./data";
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

export interface FlowProps {
  completion: Completion;
  wallet: WalletState;
  developer: boolean;
  onLanded: (landed: Landed) => void;
  onClose: () => void;
}

function now(): string {
  return new Date().toLocaleTimeString("en-US", {
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

const EXPLORER = (signature: string) =>
  `https://explorer.solana.com/tx/${signature}?cluster=devnet`;

/// The service's plan for complete slots, asked for again once the slots hold still.
function usePreview(props: FlowProps, slots: Slots, draft: boolean): Preview {
  const session = useSession();
  const lane = useLane();
  const action = props.completion.action;
  const settledKey = useDebounced(JSON.stringify(slots), PLAN_DEBOUNCE_MS);
  const settled = settledKey === JSON.stringify(slots) ? slots : null;
  const complete =
    settled !== null && Object.keys(problemsOf(action, settled, props.wallet)).length === 0;
  const runs = runsOnDevnet(action);

  const planned = useQuery({
    queryKey: ["plan", session.bunker.vault, lane, action.id, settledKey],
    queryFn: async () => {
      const chosen =
        settled === null ? null : await intentFor(action, settled, props.wallet, session.payer);
      if (chosen === null) return null;

      if (lane === null) return null;

      const planned = await plan(chosen.intent, session.payer, {
        vault: session.bunker.vault,
        lane,
      });
      const guarantees = await guaranteesOf(planned.intent, chosen.outputs, props.wallet);

      return { planned, newKeys: chosen.newKeys, guarantees };
    },
    enabled: draft && runs && complete && lane !== null,
    staleTime: PLAN_FRESH_MS,
    gcTime: 0,
    retry: false,
  });

  if (!runs) return { kind: "unsupported" };
  if (!complete)
    return Object.keys(problemsOf(action, slots, props.wallet)).length === 0
      ? { kind: "planning" }
      : { kind: "incomplete" };
  if (planned.isError) return { kind: "failed", message: describeUnknown(planned.error) };
  if (planned.data === undefined) return { kind: "planning" };
  if (planned.data === null) return { kind: "unsupported" };

  return { kind: "ready", ...planned.data };
}

/// Signing one planned request: the owner signs its text, then the page sends its transactions.
/// `phase` follows the mutation, and the owner's signature moves it from signing to landing.
function useSigning(props: FlowProps, slots: Slots) {
  const session = useSession();
  const [textSigned, setTextSigned] = useState(false);
  const action = props.completion.action;

  const signing = useMutation({
    mutationFn: async (ready: Extract<Preview, { kind: "ready" }>) => {
      setTextSigned(false);
      const signText = async (step: TextStep) => {
        const signature = await signOwnerText(session.owner, step.text);
        setTextSigned(true);
        return signature;
      };
      const signatures = await run(ready.planned, signText, session.payer, ready.newKeys);

      return signatures.at(-1) ?? "";
    },
    onSuccess: (signature) => {
      const said = sentence(action, slots, props.wallet);
      props.onLanded({
        activity: { title: said, description: `Landed in ${short(signature)}`, time: now() },
        event: `${said}: landed on devnet`,
      });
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

/// One action, from its sentence to what landed. The slots are fixed once the owner signs, so a
/// later change to the wallet cannot change what the page says was signed.
export function ActionFlow(props: FlowProps) {
  const [slots, setSlots] = useState<Slots>({ ...EMPTY_SLOTS, ...props.completion.slots });
  const [howOpen, setHowOpen] = useState(false);
  const action = props.completion.action;
  const { signing, phase } = useSigning(props, slots);
  const planned = usePreview(props, slots, phase === "draft");
  const preview: Preview = signing.isError
    ? { kind: "failed", message: describeUnknown(signing.error) }
    : planned;
  const signature = signing.data;

  return (
    <div className="flex flex-col gap-lg">
      <SentenceBuilder
        action={action}
        slots={slots}
        wallet={props.wallet}
        icon={ACTION_ICONS[action.id]}
        developer={props.developer}
        phase={phase}
        preview={preview}
        onSlots={(next) => {
          signing.reset();
          setSlots(next);
        }}
        onSign={() => {
          if (planned.kind === "ready") signing.mutate(planned);
        }}
        onCancel={props.onClose}
        onHow={() => setHowOpen(true)}
      />

      {signature !== undefined && (
        <div className="flex flex-col gap-md">
          <ChatEvent.Root>
            <CoinsIcon aria-hidden />
            <ChatEvent.Text>
              {sentence(action, slots, props.wallet)}: landed on devnet
            </ChatEvent.Text>
            <Link href={EXPLORER(signature)}>View on explorer</Link>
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
        preview={preview}
      />
    </div>
  );
}
