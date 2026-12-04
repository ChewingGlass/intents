// One request through the service (`DESIGN.md`, 4.1). The first answer asks the owner to sign the
// bunker's text, which the page shows before the owner's wallet does. The steps after it are the
// transactions, which the page's fee payer signs and sends.

import { type Answer, isTextStep, type TextStep } from "@sdp/intents-client/service";

import { CLUSTER, service } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import type { FeePayer } from "@/devnet/fee-payer";
import { sleep } from "@/devnet/rpc";
import { type NewKey, signAndSend } from "@/devnet/send";
import { serviceCall } from "@/devnet/service-call";

export interface IntentRequest {
  interface: string;
  implementation?: string;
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

/// `chewing.glass/token.transfer@^1` for version `1.2.0`.
export function caretRange(id: string, version: string): string {
  return `${id}@^${version.split(".")[0]}`;
}

/// The first approved implementation that applies to the inputs, when the intent leaves it open.
/// The registry decides which apply, from each implementation's `applies` checks.
export async function resolved(
  intent: IntentRequest,
  payer: Pick<FeePayer, "address">
): Promise<IntentRequest> {
  if (intent.implementation !== undefined) return intent;

  const [id = "", version = "1.0.0"] = intent.interface.split("@");
  const candidates = await serviceCall(() =>
    service.matches(id, version, {
      inputs: intent.inputs,
      payers: { fee: payer.address },
    })
  );
  const chosen = candidates.find(
    (candidate) => candidate.approved && candidate.status === "applies"
  );

  if (chosen === undefined) {
    const reasons = candidates.map(
      (candidate) => `${candidate.id}: ${candidate.reason ?? candidate.status}`
    );
    return fail({
      kind: "notOnDevnet",
      reason: `No implementation on devnet applies.\n${reasons.join("\n")}`,
    });
  }

  return { ...intent, implementation: caretRange(chosen.id, chosen.version) };
}

/// The bunker that acts, and the lane whose nonce its text names (`@/devnet/lanes`).
export interface Acting {
  vault: string;
  lane: number;
}

/// The service plans the owner's text, not a transaction for the vault to sign.
export async function plan(
  intent: IntentRequest,
  payer: FeePayer,
  acting: Acting
): Promise<Planned> {
  const chosen = await resolved(intent, payer);
  const answer = await serviceCall(() =>
    service.start({
      wallet: { type: "bunker", address: acting.vault, lane: acting.lane },
      spec: "sdp-intents@1.0",
      kind: "plan",
      cluster: CLUSTER,
      payers: { fee: payer.address },
      intents: [chosen],
    })
  );
  const first = answer.next.kind === "sign" ? answer.next.steps[0] : undefined;

  if (first === undefined || !isTextStep(first)) {
    return fail({
      kind: "wallet",
      reason: "The service did not ask the owner to sign a text, so the vault is not acting.",
    });
  }

  return { answer, text: first, intent: chosen };
}

/// The owner signs the planned text, then the page sends each transaction. Returns the signatures
/// of the transactions that landed.
export async function run(
  planned: Planned,
  signText: (step: TextStep) => Promise<string>,
  payer: FeePayer,
  newKeys: NewKey[] = []
): Promise<string[]> {
  let answer = planned.answer;
  const landed: string[] = [];

  for (;;) {
    const { next } = answer;

    if (next.kind === "done") return landed;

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
        const signature = await signAndSend(step.transaction, payer, newKeys);
        landed.push(signature);
        signatures.push(signature);
      }
    }

    if (next.then === "done") return landed;

    answer = await serviceCall(() => service.resume({ progress: answer.progress, signatures }));
  }
}
