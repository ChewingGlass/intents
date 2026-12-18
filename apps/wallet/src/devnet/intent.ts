// One request through the service. The service renders the text that the owner's Vector account
// verifies, and the page shows it before the owner's wallet signs it. A relayed text runs through
// Kora. A text that creates an account whose own key must sign, such as a coin's mint, also runs
// through Kora. The service answers the message, and each new key signs it after the page approves it.
// The owner's wallet pays for a `Migrate` and a follow. An ML-DSA-44 owner's page payer writes the
// signature buffer of a relayed text that does not hold the owner's signature inline.

import { base58, fromBase64, toBase64 } from "@intents/client/encoding";
import type { KeptOutput } from "@intents/client/service";
import { signerAddresses, unsignedTransaction } from "@intents/client/transaction-layout";
import type { ExpectedInstruction } from "@intents/client/vector-create-review";
import { SignatureBufferRefused } from "@intents/client/vector-signature-buffer-review";
import { reviewVectorSubmit, VectorSubmitRefused } from "@intents/client/vector-submit-review";
import type { IntentRequest } from "@intents/command/fill/prepare";
import type { NewKey } from "@intents/command/fill/service";
import type { ReviewedVectorText, VectorApproval, VectorServiceChoices } from "@intents/verifier";
import { VerifyError } from "@intents/verifier";
import { chainOrWallNowMs, syncChainClock } from "@/devnet/chain-clock";
import { CLUSTER } from "@/devnet/config";
import {
  DevnetError,
  type DevnetFailure,
  fail,
  isBlockhashNotFound,
  sendingMessage,
} from "@/devnet/errors";
import { type OwnerTextSignature, signOwnerText } from "@/devnet/owner";
import { landAsPayer, type Payer, routeOf } from "@/devnet/payer";
import { confirm, multipleAccounts, sendTransaction } from "@/devnet/rpc";
import { readScope } from "@/devnet/scope";
import type { Session } from "@/devnet/session";
import {
  type CoSignature,
  type PrepareRequest,
  prepareBody,
  prepareText,
  relaySigned,
  type SubmittedText,
  submitText,
  type VectorPreview,
} from "@/devnet/vector";
import {
  approveVectorRelay,
  guardRegistrationsOf,
  reviewSignatureBuffer,
  reviewVectorText,
  signatureBufferOf,
} from "@/devnet/verifier";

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
  /// The validity window and the relay fee, which the service chose. The review bounds the window by
  /// the wallet's lifetime, and the page refuses a fee above `MAX_RELAY_LAMPORTS`.
  serviceChosen: VectorServiceChoices;
  /// The reviewed form of the prepared transaction, which a new key's transaction must have.
  commitment: string;
  /// The instructions that a send without the relay can run before the Verify, each list one choice.
  setups: readonly (readonly ExpectedInstruction[])[];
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
      ...(request.signatureWriter === undefined
        ? {}
        : { signatureWriter: request.signatureWriter }),
      text: preview.text,
      message: preview.message,
    });
    if (result.systemWallet !== request.wallet.vault)
      return fail({ kind: "wallet", reason: "The text names another vault than this wallet's." });

    if (!withinRelayCeiling(result.serviceChosen.relayLamports))
      return fail({
        kind: "wallet",
        reason: `The relay fee is above the page's limit of ${MAX_RELAY_LAMPORTS} lamports.`,
      });

    return result;
  } catch (error) {
    if (error instanceof VerifyError)
      return fail({ kind: "wallet", reason: `The page refused the text: ${error.message}` });

    throw error;
  }
}

/// The highest relay fee that the page accepts. It is 20 times the 5,000 lamports that the devnet
/// relay charges, which leaves room for a change of that fee.
export const MAX_RELAY_LAMPORTS = 100_000n;

/// Whether a relay fee in decimal lamports, or no fee, is at most `MAX_RELAY_LAMPORTS`.
export const withinRelayCeiling = (lamports: string | null): boolean =>
  lamports === null || (/^\d+$/.test(lamports) && BigInt(lamports) <= MAX_RELAY_LAMPORTS);

/// The phrase that the service's refusal of a relay ends with.
export const WITHOUT_RELAY_HINT = "send it without the relay";

/// The Vector account signs a `Migrate`, so the system wallet cannot pay its rent. The relayer never
/// pays rent, so the owner's wallet pays for a `Migrate`.
const MIGRATE_INTERFACE = "chewing.glass/vector.migrate@";
/// A follow can register the wallet with the guards of the followed scope, which the relayer does not
/// pay. A new wallet's vault also holds no SOL for the relay fee yet.
const FOLLOW_INTERFACE = "chewing.glass/scope.follow@";
const GUARD_REGISTRATION_COUNTER_POSITION = 4;

/// Plans `intent` for the session's account. Each new key signs the relayed transaction beside Kora.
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
  const migrates = intents.some(({ interface: name }) => name.startsWith(MIGRATE_INTERFACE));
  if (migrates && newKeys.length > 0)
    fail({ kind: "wallet", reason: "A Migrate cannot create an account with a new key." });

  const setups = await setupsBeforeVerify(intents, session);
  const prepared = (relay: boolean) =>
    plannedWith(
      {
        wallet: session.wallet,
        owner: routeOf(session.owner, postQuantum).owner,
        feePayer: postQuantum?.payer.address,
        intents,
        relay,
        ...(relay && postQuantum !== undefined
          ? { signatureWriter: postQuantum.payer.address }
          : {}),
      },
      intent,
      setups
    );
  const follows = intents.some(({ interface: name }) => name.startsWith(FOLLOW_INTERFACE));
  if (migrates || follows) return prepared(false);

  return postQuantum === undefined ? prepared(true) : relayedOrDirect(prepared, newKeys);
}

/// The setups that the service puts before the Verify: the registration with each guard of a
/// followed scope whose counter the wallet does not have, which the page builds from its own reads.
async function setupsBeforeVerify(
  intents: readonly IntentRequest[],
  session: Session
): Promise<ExpectedInstruction[][]> {
  const follow = intents.find(({ interface: name }) => name.startsWith(FOLLOW_INTERFACE));
  const followed = follow?.inputs.follows;
  if (typeof followed !== "string") return [[]];

  const payer = session.postQuantum?.payer.address ?? session.owner.address;
  const scope = { address: followed, guards: (await readScope(followed)).guards };
  const registrations = await guardRegistrationsOf(scope, payer, session.wallet.vault);
  const counters = registrations.map(
    ({ accounts }) =>
      accounts[GUARD_REGISTRATION_COUNTER_POSITION]?.address ??
      fail({ kind: "wallet", reason: "A guard registration names no counter." })
  );
  const held = await multipleAccounts(counters);

  return [registrations.filter((_, at) => held[at] === null)];
}

/// The service relays an ML-DSA-44 text. When it refuses the relay, the page plans a text without
/// new keys for the payer. A direct send cannot carry the signature of a new key.
async function relayedOrDirect(
  prepared: (relay: boolean) => Promise<Planned>,
  newKeys: readonly NewKey[]
): Promise<Planned> {
  try {
    return await prepared(true);
  } catch (error) {
    if (newKeys.length === 0 && error instanceof DevnetError && refusesRelay(error.failure))
      return prepared(false);

    throw error;
  }
}

/// Whether the service refused the relay because the owner's signature does not fit inline.
const refusesRelay = (failure: DevnetFailure): boolean =>
  failure.kind === "service" && failure.message.includes(WITHOUT_RELAY_HINT);

async function plannedWith(
  request: PrepareRequest,
  intent: IntentRequest,
  setups: readonly (readonly ExpectedInstruction[])[]
): Promise<Planned> {
  const { relay } = request;
  const [preview] = await Promise.all([prepareText(request), syncChainClock()]);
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
    setups,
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
/// It compares the window with chain time, and with wall time when the chain clock is unknown.
/// It refuses a text whose window ended before the wallet opened, and a signature that came back
/// after the window ended, so the page never sends a text that the service has dropped.
export async function signPlanned(planned: Planned, session: Session): Promise<OwnerTextSignature> {
  const { expiresAt } = planned.serviceChosen;
  if (hasExpired(expiresAt)) return fail({ kind: "previewExpired", signed: false });

  const signature = await signOwnerText(session.owner, planned.text.text);
  if (hasExpired(expiresAt)) return fail({ kind: "previewExpired", signed: true });

  return signature;
}

const hasExpired = (expiresAt: number): boolean => chainOrWallNowMs() >= expiresAt * 1000;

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
    const approval = {
      cluster: CLUSTER,
      wallet: session.wallet.address,
      commitment: planned.commitment,
      signature: base58(signed.signature),
    };
    const relayed = { newKeys, approval, signed, payer: session.postQuantum?.payer };
    const signature = await landRelayed(submitted, relayed).catch(async (error: unknown) => {
      if (!resubmits(error, submitted)) throw error;

      const resubmitted = await submitText(planned.preview.preview, signed);
      return landRelayed(resubmitted, relayed);
    });

    return { signatures: [signature], textSignature, answer };
  }

  const reviewed = { prepared: planned.preview.message, signed, setups: planned.setups };

  return { signatures: await landUnrelayed(session, submitted, reviewed), textSignature, answer };
}

/// Whether the page submits the signed text again after Kora did not know the blockhash. The service
/// then builds the message at a new blockhash. The owner signed the text, which holds no blockhash,
/// so the owner does not sign again. A relay that wrote a signature buffer does not submit again,
/// because its buffer messages already ran.
const resubmits = (error: unknown, submitted: SubmittedText): boolean =>
  isBlockhashNotFound(error) &&
  submitted.messageBytes !== null &&
  submitted.signatureBufferMessages.length === 0;

/// What the page holds to land a relayed text: the new keys, the owner's approval and signature, and
/// the payer of an ML-DSA-44 owner.
interface RelayedLanding {
  newKeys: readonly NewKey[];
  approval: VectorApproval;
  signed: OwnerTextSignature;
  payer: Payer | undefined;
}

/// Answers the signature of a relayed transaction. Kora sends it at once when no new key signs.
/// Otherwise the new keys sign the message that the service returned, and Kora then sends it. An
/// ML-DSA-44 owner's payer first fills the signature buffer, and closes it after the relay.
async function landRelayed(
  submitted: SubmittedText,
  { newKeys, approval, signed, payer }: RelayedLanding
): Promise<string> {
  if (submitted.messageBytes === null) {
    if (submitted.signature === null || newKeys.length > 0)
      return fail({ kind: "wallet", reason: "The relay sent no transaction." });

    await confirm(submitted.signature);

    return submitted.signature;
  }

  const expected = newKeys.map((key) => key.address);
  if (!sameAddresses(submitted.coSigners, expected))
    return fail({
      kind: "wallet",
      reason: "The service asks for other signers than the new keys of this request.",
    });

  const message = fromBase64(submitted.messageBytes);
  if (submitted.signatureBufferMessages.length === 0)
    return relayApproved(message, newKeys, approval, undefined);

  if (payer === undefined)
    return fail({ kind: "wallet", reason: "The relay needs a signature buffer and no payer." });

  const buffer = await reviewedBuffer(payer, signed, submitted);
  await landAsPayer(payer, buffer.fill);
  try {
    const sent = await relayApproved(message, newKeys, approval, payer.address);
    await landAsPayer(payer, buffer.close);

    return sent;
  } catch (error) {
    await landAsPayer(payer, buffer.close).catch(() => undefined);

    throw error;
  }
}

/// The messages that fill and close the payer's signature buffer, in the order that they land.
interface BufferMessages {
  fill: readonly string[];
  close: readonly string[];
}

/// The service's buffer messages, once the page finds that they write the owner's signature into
/// the payer's buffer and close it to the payer. A text without buffer messages answers none.
async function reviewedBuffer(
  payer: Payer,
  signed: OwnerTextSignature,
  { signatureBufferMessages: fill, closeMessageBytes: close }: SubmittedText
): Promise<BufferMessages> {
  if (fill.length === 0 && close === null) return { fill: [], close: [] };

  try {
    await reviewSignatureBuffer({
      writer: payer.address,
      signature: signed.signature,
      fill,
      close,
    });
  } catch (error) {
    if (error instanceof SignatureBufferRefused)
      return fail({ kind: "wallet", reason: `The page refused the transaction: ${error.message}` });

    throw error;
  }

  return { fill, close: close === null ? [] : [close] };
}

/// The new keys sign the approved `message`, and Kora sends it.
async function relayApproved(
  message: Uint8Array,
  newKeys: readonly NewKey[],
  approval: VectorApproval,
  signatureWriter: string | undefined
): Promise<string> {
  const signatures = await coSign(message, newKeys, approval);
  const sent = await relaySigned(toBase64(message), signatures, signatureWriter);
  await confirm(sent);

  return sent;
}

const sameAddresses = (found: readonly string[], expected: readonly string[]): boolean =>
  found.length === expected.length && expected.every((address) => found.includes(address));

/// What the page holds to review a submitted text: the prepared message that it reviewed, the owner's
/// signature, and the setups that the service can put before its Verify.
export interface ReviewedSubmit {
  prepared: string;
  signed: OwnerTextSignature;
  setups: readonly (readonly ExpectedInstruction[])[];
}

/// Lands a submitted text that the relay does not send. The owner's wallet pays, or the payer of an
/// ML-DSA-44 owner, which first writes the signature buffer when the text does not hold the signature
/// inline. Answers the signatures with the Verify last.
export async function landUnrelayed(
  session: Session,
  submitted: SubmittedText,
  reviewed: ReviewedSubmit
): Promise<string[]> {
  const { messageBytes } = submitted;
  if (messageBytes === null)
    return fail({ kind: "wallet", reason: "The service returned no transaction to sign." });

  const payer = session.postQuantum?.payer;
  const { signed } = reviewed;
  try {
    reviewVectorSubmit({
      prepared: reviewed.prepared,
      submitted: messageBytes,
      signature: signed.signature,
      envelope: signed.envelope === undefined ? new Uint8Array() : fromBase64(signed.envelope),
      signatureBuffer: payer === undefined ? null : await signatureBufferOf(payer.address),
      setups: reviewed.setups,
    });
  } catch (error) {
    if (error instanceof VectorSubmitRefused)
      return fail({ kind: "wallet", reason: `The page refused the transaction: ${error.message}` });

    throw error;
  }

  if (payer !== undefined)
    return landSubmitted(payer, await reviewedBuffer(payer, signed, submitted), messageBytes);

  return [await sendDirect(session, fromBase64(messageBytes))];
}

/// Lands an ML-DSA-44 owner's messages: the signature buffer, then the Verify, then the close of
/// the buffer. Answers the signatures with the Verify last, because callers read the last one.
async function landSubmitted(
  payer: Payer,
  buffer: BufferMessages,
  verifyMessage: string
): Promise<string[]> {
  const before = buffer.fill;
  const landed = await landAsPayer(payer, [...before, verifyMessage, ...buffer.close]);
  const verify = landed[before.length];
  if (verify === undefined) return fail({ kind: "wallet", reason: "The Verify did not land." });

  return [...landed.slice(0, before.length), ...landed.slice(before.length + 1), verify];
}

/// The owner's wallet signs and pays. The message has no other signer.
async function sendDirect(session: Session, message: Uint8Array): Promise<string> {
  const { signOwnTransaction } = session.owner;
  if (signOwnTransaction === null)
    return fail({ kind: "wallet", reason: `${session.owner.wallet.name} signs no transactions.` });

  if (!sameAddresses(signerAddresses(message), [session.owner.address]))
    return fail({
      kind: "wallet",
      reason: "The transaction asks for other signers than the owner.",
    });

  const wire = unsignedTransaction(message, []);

  return sendingMessage(toBase64(message), async () => {
    const sent = await sendTransaction(await signOwnTransaction(wire));
    await confirm(sent);

    return sent;
  });
}

/// Each new key signs `message` once the page approves it as the reviewed transaction with the
/// owner's signature. The approved transaction must name the new keys as its only co-signers.
async function coSign(
  message: Uint8Array,
  newKeys: readonly NewKey[],
  approval: VectorApproval
): Promise<CoSignature[]> {
  const approved = await approveVectorRelay(message, approval).catch((error: unknown) => {
    if (error instanceof VerifyError)
      return fail({ kind: "wallet", reason: `The page refused the transaction: ${error.message}` });

    throw error;
  });
  if (
    !sameAddresses(
      approved.coSigners,
      newKeys.map((key) => key.address)
    )
  )
    return fail({
      kind: "wallet",
      reason: "The approved transaction asks for other signers than the new keys.",
    });

  return Promise.all(
    newKeys.map(async (key) => ({
      address: key.address,
      signature: base58(await key.sign(approved)),
    }))
  );
}
