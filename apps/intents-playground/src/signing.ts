import {
  connectedWallet,
  signedTransaction,
  signerAddresses,
  signTransaction,
} from "@sdp/intents-client/browser-wallet";
import { base58, fromBase58, fromBase64, toBase64 } from "@sdp/intents-client/encoding";
import { newKeySignatures } from "@sdp/intents-client/new-keys";
import { knownIntents, type SignStep, type TextStep } from "@sdp/intents-client/service";
import type {
  ApprovedRelayTransaction,
  BunkerApproval,
  OwnerReviewRequest,
} from "@sdp/intents-verifier";
import { api } from "@/api";
import { signText } from "@/bunker";
import { surfnetRpc } from "@/rpc";
import {
  approveBunkerRelay,
  reviewOwnerAuthorization,
  type Verified,
  verifyPlan,
} from "@/verifier";

type Transaction = NonNullable<SignStep["transaction"]>;

export type SigningReview = { kind: "bunker"; approved: ApprovedRelayTransaction } | RegistryReview;

interface RegistryReview {
  kind: "registry";
  verified: Verified;
  intents: string[];
  message: Uint8Array;
}

class VerifiedIntentTransaction {
  readonly #message: Uint8Array;
  readonly unverified: number[];
  readonly intents: string[];

  private constructor(review: RegistryReview) {
    this.#message = review.message.slice();
    this.unverified = [...review.verified.unverified];
    this.intents = [...review.intents];
  }

  static approved(review: RegistryReview, acceptUnverified: boolean): VerifiedIntentTransaction {
    const { verified } = review;
    if (!verified.matches || verified.intents.length === 0)
      throw new Error(
        "The transaction does not prove the step's message, so the wallet does not sign."
      );

    if (verified.unverified.length > 0 && !acceptUnverified)
      throw new Error(`Instructions ${verified.unverified.join(", ")} are in no checked segment.`);

    return new VerifiedIntentTransaction(review);
  }

  message(): Uint8Array {
    return this.#message.slice();
  }
}

export async function reviewStep(
  step: SignStep,
  approvals: readonly BunkerApproval[]
): Promise<SigningReview> {
  const transaction = step.transaction;
  if (transaction === undefined) throw new Error("the step holds no transaction");

  const message = fromBase64(transaction.messageBytes);
  const approved = await approveBunkerRelay(message, approvals);
  if (approved !== null) return { kind: "bunker", approved };

  const intents = knownIntents(step);

  return {
    kind: "registry",
    verified: await verifyPlan(message, step.message, intents),
    intents,
    message,
  };
}

export async function signAndSendStep(
  step: SignStep,
  approvals: readonly BunkerApproval[],
  request: object,
  acceptUnverified: boolean
): Promise<{ signature: string }> {
  const transaction = step.transaction;
  if (transaction === undefined) throw new Error("the step holds no transaction");

  const review = await reviewStep({ ...step, transaction }, approvals);
  if (review.kind === "bunker") {
    const { approved } = review;
    const requestedKeys = approved.coSigners.filter((key) => hasInput(request, key));
    const newKeys = await newKeySignatures(approved, requestedKeys);
    const presigned = [...transaction.presigned, ...newKeys];

    return signAndSend({ ...transaction, presigned }, approved);
  }

  return signAndSend(transaction, VerifiedIntentTransaction.approved(review, acceptUnverified));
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
  planned: Transaction,
  signing: VerifiedIntentTransaction | ApprovedRelayTransaction
): Promise<{ signature: string }> {
  const message = signing.message();
  const transaction = { ...planned, messageBytes: toBase64(message) };
  const { unverified, intents, relay } =
    signing instanceof VerifiedIntentTransaction
      ? { unverified: signing.unverified, intents: signing.intents, relay: null }
      : { unverified: [], intents: [], relay: signing };
  const connected = connectedWallet.get();
  const address = connected?.account.address;
  const signs = address !== undefined && signerAddresses(message).includes(address);
  const approval = relay?.approval ?? null;

  if (connected === null || !signs) return api.send(transaction, unverified, intents, approval);

  if (relay !== null && address !== relay.feePayer)
    throw new Error("Only the fee payer's wallet signs a bunker relay transaction.");

  const presigned = transaction.presigned.map((entry) => ({
    address: entry.address,
    signature: fromBase58(entry.signature),
  }));
  const signature = await signTransaction(connected, message, presigned);
  const all = [...presigned, { address: connected.account.address, signature }];
  const complete = signedTransaction(message, all);
  if (complete !== null) return { signature: await sendRaw(complete) };

  return api.send(
    {
      ...transaction,
      presigned: all.map((entry) => ({ ...entry, signature: base58(entry.signature) })),
    },
    unverified,
    intents,
    approval
  );
}

async function sendRaw(transaction: Uint8Array): Promise<string> {
  const body = await surfnetRpc("sendTransaction", [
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

export async function signBunkerText(step: TextStep, request: object): Promise<BunkerApproval> {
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
  const relay = usesRelay ? ((await api.bunker(owner)).relay ?? null) : null;
  const feePayer = relay?.feePayer ?? (record(request.payers) ? request.payers.fee : undefined);
  const lane = request.wallet.lane ?? 0;
  if (typeof feePayer !== "string" || typeof lane !== "number" || (usesRelay && relay === null))
    throw new Error("The bunker request has no fee payer or lane.");

  const review = await reviewOwnerAuthorization(
    {
      kind: "execute",
      owner,
      vault: request.wallet.address,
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

  const signature = await signText(connected, review.consume(owner));

  return { owner, signature, commitment: review.execution.commitment };
}
