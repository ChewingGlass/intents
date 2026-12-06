// One request through the service (`DESIGN.md`, 4.1). The first answer asks the owner to sign the
// bunker's text, which the page shows before the owner's wallet does. The service then has Kora sign
// the transaction as its fee payer, and sends it. A transaction that a new account's key must also
// sign comes back to the page, which signs as that key and sends it through the relay.

import {
  type Answer,
  isTextStep,
  type LandedOutputs,
  type TextStep,
} from "@sdp/intents-client/service";
import type { IntentRequest } from "@sdp/intents-command/fill/prepare";
import type { NewKey } from "@sdp/intents-command/fill/service";

import { CLUSTER, RELAY_EXECUTION, service } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import { sleep } from "@/devnet/rpc";
import { relayCoSigned, sending } from "@/devnet/send";
import { serviceCall } from "@/devnet/service-call";

/// A planned request whose next step is the owner's text.
export interface Planned {
  /// The body of `POST /v1/intents`, as the page sent it.
  request: Record<string, unknown>;
  answer: Answer;
  text: TextStep;
  /// The intent as the page sent it, with its implementation resolved.
  intent: IntentRequest;
}

const WAIT_FALLBACK_MS = 2000;

/// The bunker that acts, and the lane whose nonce its text names (`@/devnet/lanes`).
export interface Acting {
  vault: string;
  lane: number;
}

/// The service plans the owner's text, not a transaction for the vault to sign. The display names
/// only what the owner's book labels, so the page names the other addresses itself (`@/names`).
export async function plan(intent: IntentRequest, acting: Acting): Promise<Planned> {
  const request = {
    wallet: { type: "bunker", address: acting.vault, lane: acting.lane },
    spec: "sdp-intents@1.0",
    kind: "plan",
    cluster: CLUSTER,
    execution: RELAY_EXECUTION,
    intents: [intent],
  };
  const answer = await serviceCall(() => service.start(request));
  const first = answer.next.kind === "sign" ? answer.next.steps[0] : undefined;

  if (first === undefined || !isTextStep(first)) {
    return fail({
      kind: "wallet",
      reason: "The service did not ask the owner to sign a text, so the vault is not acting.",
    });
  }

  return { request, answer, text: first, intent };
}

/// What a request did once every transaction landed: their signatures, and the outputs of its one
/// intent when the service read them.
export interface Ran {
  signatures: string[];
  outputs: LandedOutputs["outputs"] | null;
  /// The service's last answer, which names each landed transaction.
  answer: Answer;
}

/// The landed outputs of a request of one intent in one step. The service reads them with the
/// transaction it already reads, so the page asks for nothing more.
function landedOutputs(answer: Answer): Ran["outputs"] {
  const steps = Object.values(answer.landed ?? {});
  const [step, other] = steps;
  if (step?.status !== "landed" || other !== undefined) return null;

  const [intent, second] = step.intents;
  return second === undefined ? (intent?.outputs ?? null) : null;
}

/// The owner signs the planned text, and the relay sends each transaction.
export async function run(
  planned: Planned,
  signText: (step: TextStep) => Promise<string>,
  newKeys: NewKey[] = []
): Promise<Ran> {
  let answer = planned.answer;
  const coSigned: string[] = [];
  const landed = (): Ran => ({
    signatures: [...new Set([...answer.transactions.map((sent) => sent.signature), ...coSigned])],
    outputs: landedOutputs(answer),
    answer,
  });

  for (;;) {
    const { next } = answer;

    if (next.kind === "done") return landed();

    if (next.kind === "build")
      fail({ kind: "wallet", reason: "A private spend needs the playground's wallet." });

    if (next.kind === "wait") {
      await sleep(WAIT_FALLBACK_MS);
      answer = await serviceCall(() => service.resume({ progress: answer.progress }));
      continue;
    }

    const signatures: string[] = [];
    for (const step of next.steps) {
      if (isTextStep(step)) {
        signatures.push(await signText(step));
      } else if (step.transaction === undefined) {
        fail({ kind: "wallet", reason: `step ${step.name} holds no transaction` });
      } else {
        const signature = await relayCoSigned(step.transaction, newKeys);
        coSigned.push(signature);
        signatures.push(signature);
      }
    }

    if (next.then === "done" && !next.steps.some(isTextStep)) return landed();

    answer = await sending(() => service.resume({ progress: answer.progress, signatures }));
  }
}
