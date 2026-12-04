import { RiCoinsFill, RiCoinsLine } from "@remixicon/react";
import { ServiceError } from "@sdp/intents-client/service";
import { Button } from "@solana/ui/button";
import { ChatEvent } from "@solana/ui/chat-event";
import { icon } from "@solana/ui/icon";
import { Link } from "@solana/ui/link";
import { useEffect, useState } from "react";
import { type Planned, plan, run } from "@/devnet/intent";
import { signOwnerText } from "@/devnet/owner";
import { intentFor, runsOnDevnet } from "@/devnet/requests";
import type { NewKey } from "@/devnet/send";
import { useSession } from "@/devnet/session-context";
import { short } from "./addresses";
import { SentenceBuilder } from "./Composer";
import type { Completion } from "./completions";
import type { Landed } from "./data";
import { EMPTY_SLOTS, type Slots, sentence, type WalletState } from "./data";
import { HowItWorks } from "./HowItWorks";
import { ACTION_ICONS } from "./icons";
import { problemsOf } from "./validate";

const CoinsIcon = icon(RiCoinsLine, RiCoinsFill);

/// How long the slots must rest before the page asks the service for a plan.
const PLAN_DEBOUNCE_MS = 500;

export type Phase = "draft" | "signing" | "landing" | "done";

/// The text the owner will sign, as the service plans it for the slots.
export type Preview =
  | { kind: "incomplete" }
  | { kind: "unsupported" }
  | { kind: "planning" }
  | { kind: "ready"; planned: Planned; newKeys: NewKey[] }
  | { kind: "failed"; message: string };

export interface FlowProps {
  completion: Completion;
  wallet: WalletState;
  nonce: number;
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

/// An error's message, with each finding of the service's compiler when it names some.
function message(error: unknown): string {
  if (!(error instanceof Error)) return String(error);

  const details = error instanceof ServiceError ? error.details : null;
  const findings =
    typeof details === "object" &&
    details !== null &&
    Array.isArray(Reflect.get(details, "findings"))
      ? (Reflect.get(details, "findings") as { message?: string }[]).flatMap(
          (finding) => finding.message ?? []
        )
      : [];

  const logs =
    typeof details === "object" && details !== null && Array.isArray(Reflect.get(details, "logs"))
      ? (Reflect.get(details, "logs") as string[])
          .filter(
            (line) => line.includes("failed") || line.includes("Error") || line.includes("Log:")
          )
          .slice(-6)
      : [];

  return [error.message, ...findings, ...logs].join("\n");
}

const EXPLORER = (signature: string) =>
  `https://explorer.solana.com/tx/${signature}?cluster=devnet`;

/// The service's plan for complete slots, asked for again whenever the slots change.
function usePreview(
  props: FlowProps,
  slots: Slots,
  phase: Phase
): [Preview, (preview: Preview) => void] {
  const session = useSession();
  const [preview, setPreview] = useState<Preview>({ kind: "incomplete" });
  const action = props.completion.action;
  const complete = Object.keys(problemsOf(action, slots, props.wallet)).length === 0;
  const runs = runsOnDevnet(action, slots, props.wallet);
  const key = JSON.stringify(slots);

  useEffect(() => {
    if (phase !== "draft") return;
    if (!runs) return setPreview({ kind: "unsupported" });
    if (!complete) return setPreview({ kind: "incomplete" });

    let live = true;
    setPreview({ kind: "planning" });
    const timer = setTimeout(async () => {
      try {
        const chosen = await intentFor(action, slots, props.wallet);
        if (!live) return;
        if (chosen === null) return setPreview({ kind: "unsupported" });

        const planned = await plan(chosen.intent, session.payer, session.bunker.vault);
        if (live) setPreview({ kind: "ready", planned, newKeys: chosen.newKeys });
      } catch (error) {
        if (live) setPreview({ kind: "failed", message: message(error) });
      }
    }, PLAN_DEBOUNCE_MS);

    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [key, phase, runs, complete]);

  return [preview, setPreview];
}

/// One action, from its sentence to what landed. The slots are fixed once the owner signs, so a
/// later change to the wallet cannot change what the page says was signed.
export function ActionFlow(props: FlowProps) {
  const session = useSession();
  const [phase, setPhase] = useState<Phase>("draft");
  const [slots, setSlots] = useState<Slots>({ ...EMPTY_SLOTS, ...props.completion.slots });
  const [preview, setPreview] = usePreview(props, slots, phase);
  const [landed, setLanded] = useState<{ landed: Landed; signature: string } | null>(null);
  const [howOpen, setHowOpen] = useState(false);
  const action = props.completion.action;

  const sign = async () => {
    if (preview.kind !== "ready") return;

    setPhase("signing");
    try {
      const signatures = await run(
        preview.planned,
        async (step) => {
          const signature = await signOwnerText(session.owner, step.text);
          setPhase("landing");
          return signature;
        },
        session.payer,
        preview.newKeys
      );
      const signature = signatures.at(-1) ?? "";
      const said = sentence(action, slots, props.wallet);
      const result: Landed = {
        activity: { title: said, description: `Landed in ${short(signature)}`, time: now() },
        event: `${said}: landed on devnet`,
      };

      setLanded({ landed: result, signature });
      setPhase("done");
      props.onLanded(result);
    } catch (error) {
      setPhase("draft");
      setPreview({ kind: "failed", message: message(error) });
    }
  };

  return (
    <div className="flex flex-col gap-lg">
      <SentenceBuilder
        action={action}
        slots={slots}
        wallet={props.wallet}
        nonce={props.nonce}
        icon={ACTION_ICONS[action.id]}
        developer={props.developer}
        phase={phase}
        preview={preview}
        onSlots={setSlots}
        onSign={sign}
        onCancel={props.onClose}
        onHow={() => setHowOpen(true)}
      />

      {landed !== null && (
        <div className="flex flex-col gap-md">
          <ChatEvent.Root>
            <CoinsIcon aria-hidden />
            <ChatEvent.Text>{landed.landed.event}</ChatEvent.Text>
            <Link href={EXPLORER(landed.signature)}>View on explorer</Link>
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
        slots={slots}
        wallet={props.wallet}
        nonce={props.nonce}
      />
    </div>
  );
}
