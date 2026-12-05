// One request through the service (`DESIGN.md`, 4.1). The first answer asks the owner to sign the
// bunker's text, which the page shows before the owner's wallet does. The service then has Kora sign
// the transaction as its fee payer, and sends it. A transaction that a new account's key must also
// sign comes back to the page, which signs as that key and sends it through the relay.

import { type Answer, isTextStep, type TextStep } from "@sdp/intents-client/service";

import { CLUSTER, RELAY_EXECUTION, service } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import { sleep } from "@/devnet/rpc";
import { type NewKey, relayCoSigned, sending } from "@/devnet/send";
import { serviceCall } from "@/devnet/service-call";

export interface IntentRequest {
  interface: string;
  implementation: string;
  inputs: Record<string, unknown>;
}

/// A planned request whose next step is the owner's text.
export interface Planned {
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

/// The service plans the owner's text, not a transaction for the vault to sign. `lists` are the
/// chosen organizations' lists, whose labels name addresses in the display and never in the text.
export async function plan(
  intent: IntentRequest,
  acting: Acting,
  lists: readonly string[] = []
): Promise<Planned> {
  const answer = await serviceCall(() =>
    service.start({
      wallet: { type: "bunker", address: acting.vault, lane: acting.lane },
      spec: "sdp-intents@1.0",
      kind: "plan",
      cluster: CLUSTER,
      execution: RELAY_EXECUTION,
      displayLists: [...lists],
      intents: [intent],
    })
  );
  const first = answer.next.kind === "sign" ? answer.next.steps[0] : undefined;

  if (first === undefined || !isTextStep(first)) {
    return fail({
      kind: "wallet",
      reason: "The service did not ask the owner to sign a text, so the vault is not acting.",
    });
  }

  return { answer, text: first, intent };
}

/// The owner signs the planned text, and the relay sends each transaction. Returns the signatures
/// of the transactions that landed.
export async function run(
  planned: Planned,
  signText: (step: TextStep) => Promise<string>,
  newKeys: NewKey[] = []
): Promise<string[]> {
  let answer = planned.answer;
  const coSigned: string[] = [];
  const landed = () => [
    ...new Set([...answer.transactions.map((sent) => sent.signature), ...coSigned]),
  ];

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
