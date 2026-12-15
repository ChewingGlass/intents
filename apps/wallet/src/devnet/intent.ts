// One request through the service. The service renders the text that the owner's Vector account
// verifies, and the page shows it before the owner's wallet signs it. A relayed text runs through
// Kora. A text that creates an account whose own key must sign, such as a coin's mint, runs
// directly: the owner's wallet pays, and the new keys co-sign.

import { base58, fromBase64, toBase64 } from "@intents/client/encoding";
import type { KeptOutput } from "@intents/client/service";
import { signerAddresses, unsignedTransaction } from "@intents/client/transaction-layout";
import type { IntentRequest } from "@intents/command/fill/prepare";
import type { NewKey } from "@intents/command/fill/service";
import type { ReviewedVectorText, VectorApproval, VectorServiceChoices } from "@intents/verifier";
import { VerifyError } from "@intents/verifier";
import { CLUSTER } from "@/devnet/config";
import { fail, sendingMessage } from "@/devnet/errors";
import { type OwnerTextSignature, signOwnerText } from "@/devnet/owner";
import { landAsPayer, type Payer, routeOf } from "@/devnet/payer";
import { confirm, sendTransaction } from "@/devnet/rpc";
import type { Session } from "@/devnet/session";
import {
  type PrepareRequest,
  prepareBody,
  prepareText,
  type SubmittedText,
  submitText,
  type VectorPreview,
} from "@/devnet/vector";
import { approveVectorRelay, reviewVectorText } from "@/devnet/verifier";

/// A planned request whose next step is the owner's text.
export interface Planned {
  /// The body of `POST /v1/vector-wallets/prepare`, as the page sent it.
  request: Record<string, unknown>;
  preview: VectorPreview;
  /// Whether Kora sends the transaction. Otherwise the owner's wallet does.
  relay: boolean;
  text: {
    text: string;
    display: string[];
    guarantees: string[][];
    keptOutputs: KeptOutput[];
  };
  /// The intent as the page sent it, with its implementation resolved.
  intent: IntentRequest;
  /// The validity window and the relay fee, which the service chose and the review bounded.
  serviceChosen: VectorServiceChoices;
  /// The reviewed form of the prepared transaction, which a new key's transaction must have.
  commitment: string;
}

/// The new keys of a request and the owner's approval that they sign under.
interface CoSigning {
  newKeys: readonly NewKey[];
  approval: VectorApproval;
}

/// Reviews the service's text in the page, and refuses a text that the review does not accept.
/// The signer and the validity window then come from the review, not from the service's word.
async function reviewed(
  request: PrepareRequest,
  body: Record<string, unknown>,
  preview: VectorPreview
): Promise<ReviewedVectorText> {
  try {
    const result = await reviewVectorText({
      cluster: CLUSTER,
      wallet: request.wallet.address,
      signer: request.owner,
      plan: Object(body.plan),
      relay: request.relay,
      text: preview.text,
      message: preview.message,
    });
    if (result.systemWallet !== request.wallet.vault)
      return fail({ kind: "wallet", reason: "The text names another vault than this wallet's." });

    return result;
  } catch (error) {
    if (error instanceof VerifyError)
      return fail({ kind: "wallet", reason: `The page refused the text: ${error.message}` });

    throw error;
  }
}

/// The Vector account signs a `Migrate`, so the system wallet cannot pay its rent. The relayer never
/// pays rent, so the owner's wallet pays for a `Migrate`.
const MIGRATE_INTERFACE = "chewing.glass/vector.migrate@";

/// Plans `intent` for the session's account. A key list that holds new keys cannot ride the relay,
/// because each new key signs the transaction, so the owner's wallet pays for it.
export function plan(
  intent: IntentRequest,
  session: Session,
  newKeys: readonly NewKey[]
): Promise<Planned> {
  return planIntents([intent], session, newKeys);
}

/// Plans `intents` as one request, so the owner signs one text for all of them. `Planned.intent`
/// is the first one.
export async function planIntents(
  intents: readonly [IntentRequest, ...IntentRequest[]],
  session: Session,
  newKeys: readonly NewKey[]
): Promise<Planned> {
  const { postQuantum } = session;
  const [intent] = intents;
  if (postQuantum !== undefined && newKeys.length > 0)
    fail({
      kind: "wallet",
      reason: "An ML-DSA-44 owner cannot create an account with a new key yet.",
    });

  const migrates = intents.some(({ interface: name }) => name.startsWith(MIGRATE_INTERFACE));
  const relay = newKeys.length === 0 && postQuantum === undefined && !migrates;
  const request = {
    wallet: session.wallet,
    owner: routeOf(session.owner, postQuantum).owner,
    feePayer: postQuantum?.payer.address,
    intents,
    relay,
  };
  const preview = await prepareText(request);
  const body = prepareBody(request);
  const review = await reviewed(request, body, preview);

  return {
    request: body,
    preview,
    relay,
    intent,
    text: {
      text: review.text,
      display: [review.display],
      guarantees: [review.guarantees],
      keptOutputs: preview.keptOutputs,
    },
    serviceChosen: review.serviceChosen,
    commitment: review.commitment,
  };
}

/// What a request did once its transaction landed.
export interface Ran {
  signatures: string[];
  /// The owner's signature of the text, in base64.
  textSignature: string;
  /// The service's answer to the submit, which names the landed transaction.
  answer: Record<string, unknown>;
}

/// The owner's wallet signs the text that the page showed.
export function signPlanned(planned: Planned, session: Session): Promise<OwnerTextSignature> {
  return signOwnerText(session.owner, planned.text.text);
}

/// The service sends the transaction for the signed text, or hands it back to sign.
export async function run(
  planned: Planned,
  session: Session,
  signed: OwnerTextSignature,
  newKeys: readonly NewKey[]
): Promise<Ran> {
  const submitted = await submitText(planned.preview.preview, signed);
  const answer = { ...submitted };
  const textSignature = toBase64(signed.signature);

  if (planned.relay) {
    if (submitted.signature === null)
      return fail({ kind: "wallet", reason: "The relay sent no transaction." });

    await confirm(submitted.signature);

    return { signatures: [submitted.signature], textSignature, answer };
  }

  const approval = { commitment: planned.commitment, signature: base58(signed.signature) };
  const coSigning = newKeys.length === 0 ? null : { newKeys, approval };

  return { signatures: await landUnrelayed(session, submitted, coSigning), textSignature, answer };
}

/// Lands a submitted text that the relay does not send. The owner's wallet pays, or the payer of an
/// ML-DSA-44 owner. Answers the signatures with the Verify last.
export async function landUnrelayed(
  session: Session,
  submitted: SubmittedText,
  coSigning: CoSigning | null = null
): Promise<string[]> {
  if (submitted.messageBytes === null)
    return fail({ kind: "wallet", reason: "The service returned no transaction to sign." });

  if (session.postQuantum !== undefined)
    return landSubmitted(session.postQuantum.payer, submitted, submitted.messageBytes);

  return [await sendDirect(session, fromBase64(submitted.messageBytes), coSigning)];
}

/// Lands an ML-DSA-44 owner's messages: the signature buffer, then the Verify, then the close of
/// the buffer. Answers the signatures with the Verify last, because callers read the last one.
async function landSubmitted(
  payer: Payer,
  submitted: SubmittedText,
  verifyMessage: string
): Promise<string[]> {
  const before = submitted.signatureBufferMessages;
  const after = submitted.closeMessageBytes === null ? [] : [submitted.closeMessageBytes];
  const landed = await landAsPayer(payer, [...before, verifyMessage, ...after]);
  const verify = landed[before.length];
  if (verify === undefined) return fail({ kind: "wallet", reason: "The Verify did not land." });

  return [...landed.slice(0, before.length), ...landed.slice(before.length + 1), verify];
}

/// The owner's wallet signs and pays, and each new key signs the same message once the page
/// approves it as the reviewed transaction with the owner's signature.
async function sendDirect(
  session: Session,
  message: Uint8Array,
  coSigning: CoSigning | null
): Promise<string> {
  const { signOwnTransaction } = session.owner;
  if (signOwnTransaction === null)
    return fail({ kind: "wallet", reason: `${session.owner.wallet.name} signs no transactions.` });

  const signers = signerAddresses(message);
  const newKeys = coSigning?.newKeys ?? [];
  const expected = [session.owner.address, ...newKeys.map((key) => key.address)];
  if (signers.length !== expected.length || !expected.every((address) => signers.includes(address)))
    return fail({
      kind: "wallet",
      reason: "The transaction asks for other signers than the owner and the new keys.",
    });

  const signed = coSigning === null ? [] : await coSign(message, coSigning);
  const wire = unsignedTransaction(message, signed);

  return sendingMessage(toBase64(message), async () => {
    const sent = await sendTransaction(await signOwnTransaction(wire));
    await confirm(sent);

    return sent;
  });
}

async function coSign(
  message: Uint8Array,
  { newKeys, approval }: CoSigning
): Promise<{ address: string; signature: Uint8Array }[]> {
  const approved = await approveVectorRelay(message, approval).catch((error: unknown) => {
    if (error instanceof VerifyError)
      return fail({ kind: "wallet", reason: `The page refused the transaction: ${error.message}` });

    throw error;
  });

  return Promise.all(
    newKeys.map(async (key) => ({ address: key.address, signature: await key.sign(approved) }))
  );
}
