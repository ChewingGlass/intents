import {
  connectedWallet,
  signedTransaction,
  signTransaction,
} from "@sdp/intents-client/browser-wallet";
import { base58, fromBase58, fromBase64, toBase64 } from "@sdp/intents-client/encoding";
import { newKeySignatures } from "@sdp/intents-client/new-keys";
import type { SignStep, TextStep } from "@sdp/intents-client/service";
import type {
  ApprovedRelayTransaction,
  BunkerApproval,
  FlowCursor,
  OwnerReviewRequest,
  ReviewedFlowStep,
  ReviewedTransaction,
  SignedForm,
} from "@sdp/intents-verifier";
import { api } from "@/api";
import { bunkerOf, signText } from "@/bunker";
import { pageRpc } from "@/rpc";
import {
  approveBunkerRelay,
  reviewOwnerAuthorization,
  reviewTransaction,
  type Verified,
} from "@/verifier";

type Transaction = NonNullable<SignStep["transaction"]>;

export type SigningReview = { kind: "bunker"; approved: ApprovedRelayTransaction } | RegistryReview;

interface RegistryReview {
  kind: "registry";
  verified: Verified;
  transaction: ReviewedTransaction;
}

export async function reviewStep(
  step: SignStep,
  approvals: readonly BunkerApproval[],
  request: object,
  flow: FlowCursor
): Promise<SigningReview> {
  if (flow.kind === "complete") throw new Error("This request already has a signed operation.");

  const transaction = step.transaction;
  if (transaction === undefined) throw new Error("The step holds no transaction.");

  const message = fromBase64(transaction.messageBytes);
  const approved = await approveBunkerRelay(message, approvals);
  if (approved !== null) return { kind: "bunker", approved };

  const reviewed = await reviewTransaction(message, { kind: "registry", request, flow });
  const verified = reviewed.verified;
  if (verified === null) throw new Error("The transaction has no registry review.");

  return {
    kind: "registry",
    verified: { ...verified, matches: verified.message === step.message },
    transaction: reviewed,
  };
}

export async function signAndSendStep(
  step: SignStep,
  approvals: readonly BunkerApproval[],
  request: object,
  flow: FlowCursor
): Promise<{ signature: string; flow: Readonly<ReviewedFlowStep> | null }> {
  const transaction = step.transaction;
  if (transaction === undefined) throw new Error("The step holds no transaction.");

  const presigned = transaction.presigned.map((entry) => ({ ...entry }));
  const review = await reviewStep(step, approvals, request, flow);
  if (review.kind === "bunker") {
    const { approved } = review;
    const requestedKeys = approved.coSigners.filter((key) => hasInput(request, key));
    await checkNetworkFee(approved.message());
    const newKeys = await newKeySignatures(approved, requestedKeys);

    const sent = await signAndSend(approved, [...presigned, ...newKeys]);

    return { ...sent, flow: null };
  }

  if (!review.verified.matches) throw new Error("The transaction proves another plan message.");

  await checkNetworkFee(review.transaction.message());

  const sent = review.verified.intents.some((intent) => intent.spend !== null)
    ? await api.send(review.transaction, presigned)
    : await signAndSend(review.transaction, presigned);

  if (review.transaction.flow !== null) await confirmFlowStep(sent.signature);

  return { ...sent, flow: review.transaction.flow };
}

function containsAddress(value: unknown, address: string): boolean {
  if (value === address) return true;
  if (typeof value !== "object" || value === null) return false;

  return Object.values(value).some((entry) => containsAddress(entry, address));
}

function hasInput(value: unknown, address: string): boolean {
  if (typeof value !== "object" || value === null) return false;
  if ("inputs" in value && containsAddress(value.inputs, address)) return true;

  return Object.values(value).some((entry) => hasInput(entry, address));
}

async function signAndSend(
  signing: ReviewedTransaction | ApprovedRelayTransaction,
  presigned: Transaction["presigned"]
): Promise<{ signature: string }> {
  const message = signing.message();
  const signers = "signers" in signing ? signing.signers : [signing.feePayer];
  const connected = connectedWallet.get();
  if (connected === null || !signers.includes(connected.account.address)) {
    return api.send(signing, presigned);
  }

  const signatures = presigned.map((entry) => ({
    address: entry.address,
    signature: fromBase58(entry.signature),
  }));
  const signature = await signTransaction(connected, message, signatures);
  const all = [...signatures, { address: connected.account.address, signature }];
  const complete = signedTransaction(message, all);
  if (complete !== null) return { signature: await sendRaw(complete) };

  return api.send(
    signing,
    all.map((entry) => ({ ...entry, signature: base58(entry.signature) }))
  );
}

const MAX_NETWORK_FEE_LAMPORTS = 100_000;

async function checkNetworkFee(message: Uint8Array): Promise<void> {
  const response = await pageRpc("getFeeForMessage", [
    toBase64(message),
    { commitment: "confirmed" },
  ]);
  const result = record(response) ? response.result : null;
  const fee = record(result) ? result.value : null;

  if (typeof fee !== "number" || !Number.isSafeInteger(fee) || fee <= 0) {
    throw new Error("The RPC did not return a valid network fee for this transaction.");
  }

  if (fee > MAX_NETWORK_FEE_LAMPORTS) {
    throw new Error(`The network fee of ${fee} lamports exceeds the playground's limit.`);
  }
}

async function confirmFlowStep(signature: string): Promise<void> {
  for (let attempt = 0; attempt < 40; attempt++) {
    const response = await pageRpc("getSignatureStatuses", [
      [signature],
      { searchTransactionHistory: true },
    ]);
    const result = record(response) ? response.result : null;
    const values = record(result) ? result.value : null;
    const status: unknown = Array.isArray(values) ? values[0] : null;
    if (record(status)) {
      if (status.err !== null) throw new Error("The flow transaction failed.");
      if (status.confirmationStatus === "confirmed" || status.confirmationStatus === "finalized") {
        return;
      }
    }

    await new Promise((resolve) => setTimeout(resolve, 400));
  }

  throw new Error("The RPC did not confirm the flow transaction.");
}

async function sendRaw(transaction: Uint8Array): Promise<string> {
  const body = await pageRpc("sendTransaction", [
    toBase64(transaction),
    { encoding: "base64", preflightCommitment: "confirmed" },
  ]);
  const result = typeof body === "object" && body !== null ? Reflect.get(body, "result") : null;

  if (typeof result !== "string")
    throw new Error(`the surfnet refused the transaction: ${JSON.stringify(body)}`);

  return result;
}

function record(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

type RequestedIntent = Extract<OwnerReviewRequest, { kind: "execute" }>["intent"];

function intentOf(request: Record<string, unknown>): RequestedIntent {
  const intent: unknown =
    Array.isArray(request.intents) && request.intents.length === 1 ? request.intents[0] : undefined;
  if (
    !record(intent) ||
    typeof intent.interface !== "string" ||
    typeof intent.implementation !== "string" ||
    !record(intent.inputs)
  )
    throw new Error("The bunker review requires one locally requested intent.");

  return {
    ...intent,
    interface: intent.interface,
    implementation: intent.implementation,
    inputs: intent.inputs,
  };
}

/// The owner's approval of a relayed text, with how the owner's wallet signed it.
export type SignedApproval = BunkerApproval & { signedForm: SignedForm };

export async function signBunkerText(step: TextStep, request: object): Promise<SignedApproval> {
  const connected = connectedWallet.get();
  if (connected === null || connected.account.address !== step.signer)
    throw new Error("Connect the bunker's owner wallet to sign its text.");

  const owner = connected.account.address;
  const { text, reviewMessage } = step;
  if (
    !record(request) ||
    !record(request.wallet) ||
    request.wallet.type !== "bunker" ||
    typeof request.wallet.address !== "string" ||
    typeof reviewMessage !== "string"
  )
    throw new Error("The service did not return an unsigned relay for the requested bunker.");

  const intent = intentOf(request);
  const usesRelay = record(request.execution) && request.execution.type === "relay";
  const bunker = await bunkerOf(connected);
  if (bunker.vault !== request.wallet.address)
    throw new Error("The request names another vault than the owner's bunker.");

  const relay = usesRelay ? (bunker.relay ?? null) : null;
  const feePayer = relay?.feePayer ?? (record(request.payers) ? request.payers.fee : undefined);
  const lane = request.wallet.lane ?? 0;
  if (typeof feePayer !== "string" || typeof lane !== "number" || (usesRelay && relay === null))
    throw new Error("The bunker request has no fee payer or lane.");

  const review = await reviewOwnerAuthorization(
    {
      kind: "execute",
      owner,
      bunker: bunker.bunker,
      vaultIndex: bunker.vaultIndex,
      vault: bunker.vault,
      cluster: "mainnet",
      lane,
      message: reviewMessage,
      feePayer,
      relay,
      intent,
    },
    text
  );
  if (review.execution === null) throw new Error("The bunker request has no reviewed execution.");

  const signed = await signText(connected, review.consume(owner), bunker.bunker);

  return { owner, vault: bunker.vault, ...signed, commitment: review.execution.commitment };
}
