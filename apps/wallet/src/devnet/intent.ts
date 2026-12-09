// One request through the service (`DESIGN.md`, 4.1). The first answer asks the owner to sign the
// bunker's text, which the page shows before the owner's wallet does. The service then has Kora sign
// the transaction as its fee payer, and sends it. A transaction that a new account's key must also
// sign comes back to the page, which signs as that key and sends it through the relay.

import {
  type Answer,
  isTextStep,
  type KeptOutput,
  type LandedOutputs,
  type RelayQuote,
  type SignedText,
} from "@sdp/intents-client/service";
import type { IntentRequest } from "@sdp/intents-command/fill/prepare";
import type { NewKey } from "@sdp/intents-command/fill/service";
import type { ReviewedAuthorization } from "@sdp/intents-verifier";

import { CLUSTER, RELAY_EXECUTION, service } from "@/devnet/config";
import { fail, sendingMessage } from "@/devnet/errors";
import { confirmExecution } from "@/devnet/execution-receipt";
import { sleep } from "@/devnet/rpc";
import { relayCoSigned, sending } from "@/devnet/send";
import { serviceCall } from "@/devnet/service-call";
import { reviewOwnerAuthorization } from "@/devnet/verifier";

/// A planned request whose next step is the owner's text.
export interface Planned {
  /// The body of `POST /v1/intents`, as the page sent it.
  request: Record<string, unknown>;
  answer: Answer;
  text: {
    text: string;
    display: string[];
    guarantees: string[][];
    keptOutputs: KeptOutput[];
  };
  authorization: ReviewedAuthorization<"execute">;
  relayOwner: string;
  relayVault: string;
  relayFeePayer: string;
  /// The unsigned relay message that the owner reviewed, in base64.
  relayMessage: string;
  /// The intent as the page sent it, with its implementation resolved.
  intent: IntentRequest;
}

const WAIT_FALLBACK_MS = 2000;

/// The bunker that acts, and the lane whose nonce its text names (`@/devnet/lanes`).
export interface Acting {
  bunker: string;
  vaultIndex: number;
  vault: string;
  lane: number;
  owner: string;
  relay: RelayQuote;
}

/// The service plans the owner's text, not a transaction for the vault to sign. The display names
/// only what the owner's book labels, so the page names the other addresses itself (`@/names`).
export async function plan(
  intent: IntentRequest,
  acting: Acting,
  newKeys: readonly NewKey[]
): Promise<Planned> {
  const request = {
    wallet: { type: "bunker", address: acting.vault, lane: acting.lane },
    spec: "sdp-intents@1.0",
    kind: "plan",
    cluster: CLUSTER,
    execution: RELAY_EXECUTION,
    intents: [intent],
  };
  const answer = await serviceCall(() => service.start(request));
  const steps = answer.next.kind === "sign" ? answer.next.steps : [];
  const [first, other] = steps;

  if (
    first === undefined ||
    other !== undefined ||
    !isTextStep(first) ||
    first.signer !== acting.owner
  ) {
    return fail({
      kind: "wallet",
      reason: "The service did not ask the owner to sign a text, so the vault is not acting.",
    });
  }

  if (typeof first.reviewMessage !== "string")
    return fail({
      kind: "wallet",
      reason: "The service did not supply the unsigned relay for review.",
    });

  const authorization = await reviewOwnerAuthorization(
    {
      kind: "execute",
      owner: acting.owner,
      bunker: acting.bunker,
      vaultIndex: acting.vaultIndex,
      vault: acting.vault,
      cluster: CLUSTER,
      lane: acting.lane,
      feePayer: acting.relay.feePayer,
      relay: acting.relay,
      intent,
      message: first.reviewMessage,
    },
    first.text
  );
  const execution = authorization.execution;
  if (
    execution === null ||
    execution.coSigners.length !== newKeys.length ||
    !newKeys.every((key) => execution.coSigners.includes(key.address))
  ) {
    return fail({
      kind: "wallet",
      reason: "The relay requires different keys than this command created.",
    });
  }

  return {
    request,
    answer,
    intent,
    authorization,
    relayOwner: acting.owner,
    relayVault: acting.vault,
    relayFeePayer: acting.relay.feePayer,
    relayMessage: first.reviewMessage,
    text: {
      text: authorization.text,
      display: [execution.display],
      guarantees: [[...execution.guarantees]],
      keptOutputs: [...execution.keptOutputs],
    },
  };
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

/// The relay sends the transaction for one reviewed text. A failure names the reviewed message.
export function run(
  planned: Planned,
  signed: SignedText,
  newKeys: readonly NewKey[]
): Promise<Ran> {
  return sendingMessage(planned.relayMessage, () => relayed(planned, signed, newKeys));
}

async function relayed(
  planned: Planned,
  signed: SignedText,
  newKeys: readonly NewKey[]
): Promise<Ran> {
  const execution = planned.authorization.execution;
  if (execution === null) return fail({ kind: "wallet", reason: "No reviewed execution." });

  const { signature } = signed;
  const approval = {
    owner: planned.relayOwner,
    vault: planned.relayVault,
    signature,
    commitment: execution.commitment,
  };
  let answer = await sending(() =>
    service.resume({
      progress: planned.answer.progress,
      signatures: [signature],
      signedForm: signed.signedForm,
    })
  );
  let coSigned: Awaited<ReturnType<typeof relayCoSigned>> | null = null;
  const landed = async (): Promise<Ran> => {
    const signatures = new Set(answer.transactions.map((sent) => sent.signature));
    if (coSigned !== null) signatures.add(coSigned.signature);

    const [signature] = signatures;
    if (signature === undefined || signatures.size !== 1)
      return fail({
        kind: "wallet",
        reason: "The relay did not identify one transaction for this command.",
      });

    await confirmExecution({
      signature,
      approval,
      feePayer: planned.relayFeePayer,
      expectedMessage: coSigned?.message ?? null,
    });

    return { signatures: [signature], outputs: landedOutputs(answer), answer };
  };

  for (;;) {
    const { next } = answer;

    if (next.kind === "done") return landed();

    if (next.kind === "build")
      return fail({ kind: "wallet", reason: "A private spend needs the playground's wallet." });

    if (next.kind === "wait") {
      await sleep(WAIT_FALLBACK_MS);
      answer = await serviceCall(() => service.resume({ progress: answer.progress }));
      continue;
    }

    const [step, other] = next.steps;
    if (step === undefined || other !== undefined || isTextStep(step) || coSigned !== null)
      return fail({ kind: "wallet", reason: "A continuation needs a new review." });

    if (step.transaction === undefined)
      return fail({ kind: "wallet", reason: `step ${step.name} holds no transaction` });

    const sent = await relayCoSigned(
      step.transaction,
      step.signatureBuffer ?? null,
      approval,
      newKeys
    );
    coSigned = sent;
    if (next.then === "done") return landed();

    answer = await sending(() =>
      service.resume({ progress: answer.progress, signatures: [sent.signature] })
    );
  }
}
