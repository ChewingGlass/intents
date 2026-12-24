import {
  connectedWallet,
  signedTransaction,
  signTransaction,
} from "@intents/client/browser-wallet";
import { base58, fromBase58, fromBase64, toBase64 } from "@intents/client/encoding";
import { sendTransaction } from "@intents/client/rpc";
import type { SignStep } from "@intents/client/service";
import type { ReviewedTransaction } from "@intents/verifier";
import { api } from "@/api";
import { PAGE_RPC, pageRpc } from "@/rpc";
import { reviewTransaction, type Verified } from "@/verifier";

type Transaction = NonNullable<SignStep["transaction"]>;

export interface SigningReview {
  verified: Verified;
  transaction: ReviewedTransaction;
}

export async function reviewStep(
  step: SignStep,
  request: object,
  alreadySigned: boolean
): Promise<SigningReview> {
  if (alreadySigned) throw new Error("This request already has a signed operation.");

  const transaction = step.transaction;
  if (transaction === undefined) throw new Error("The step holds no transaction.");

  const message = fromBase64(transaction.messageBytes);
  const reviewed = await reviewTransaction(message, { kind: "registry", request });
  const verified = reviewed.verified;
  if (verified === null) throw new Error("The transaction has no registry review.");

  return {
    verified: { ...verified, matches: verified.message === step.message },
    transaction: reviewed,
  };
}

export async function signAndSendStep(
  step: SignStep,
  request: object,
  alreadySigned: boolean
): Promise<{ signature: string }> {
  const transaction = step.transaction;
  if (transaction === undefined) throw new Error("The step holds no transaction.");

  const presigned = transaction.presigned.map((entry) => ({ ...entry }));
  const review = await reviewStep(step, request, alreadySigned);

  if (!review.verified.matches) throw new Error("The transaction proves another plan message.");

  await checkNetworkFee(review.transaction.message());

  const sent = review.verified.intents.some((intent) => intent.spend !== null)
    ? await api.send(review.transaction, presigned)
    : await signAndSend(review.transaction, presigned);

  return sent;
}

async function signAndSend(
  signing: ReviewedTransaction,
  presigned: Transaction["presigned"]
): Promise<{ signature: string }> {
  const message = signing.message();
  const { signers } = signing;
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
  if (complete !== null) return { signature: await sendTransaction(PAGE_RPC, complete) };

  return api.send(
    signing,
    all.map((entry) => ({ ...entry, signature: base58(entry.signature) }))
  );
}

const MAX_NETWORK_FEE_LAMPORTS = 100_000;

async function checkNetworkFee(message: Uint8Array): Promise<void> {
  const result = await pageRpc("getFeeForMessage", [
    toBase64(message),
    { commitment: "confirmed" },
  ]);
  const fee = record(result) ? result.value : null;

  if (typeof fee !== "number" || !Number.isSafeInteger(fee) || fee <= 0) {
    throw new Error("The RPC did not return a valid network fee for this transaction.");
  }

  if (fee > MAX_NETWORK_FEE_LAMPORTS) {
    throw new Error(`The network fee of ${fee} lamports exceeds the playground's limit.`);
  }
}

function record(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
