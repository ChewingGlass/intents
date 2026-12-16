// The owner's cancel of every text that has not run. It moves the Vector account's main nonce. Each
// lane's text hashes the main nonce, so no text that the owner signed before the cancel can run. Kora
// sends the cancel and the vault pays the relay fee, which the text states. The verifier admits that
// only under an editable own scope with no guard while it runs. Otherwise the service refuses, and
// the owner's wallet sends an unpaid cancel and pays. The page reads the transaction and refuses
// any payment other than the relay fee that the text states.

import { base58, fromBase64 } from "@intents/client/encoding";
import { VectorCancelRefused } from "@intents/client/vector-cancel-review";
import { z } from "zod";

import { CLUSTER } from "@/devnet/config";
import { DevnetError, type DevnetFailure, fail } from "@/devnet/errors";
import { landUnrelayed, MAX_RELAY_LAMPORTS } from "@/devnet/intent";
import { signOwnerText } from "@/devnet/owner";
import { routeOf } from "@/devnet/payer";
import { accountInfo, confirm } from "@/devnet/rpc";
import { serviceCall } from "@/devnet/service-call";
import { servicePost } from "@/devnet/service-http";
import type { Session } from "@/devnet/session";
import {
  ED25519_VERIFIER,
  ML_DSA_44_VERIFIER,
  submitText,
  VECTOR_PROGRAM,
  type VectorWallet,
} from "@/devnet/vector";
import { reviewVectorCancel } from "@/devnet/verifier";

const NETWORK_NAMES: Record<string, string> = {
  mainnet: "Mainnet",
  devnet: "Devnet",
  testnet: "Testnet",
};

const Prepared = z.object({
  preview: z.string(),
  text: z.string(),
  message: z.string(),
  signer: z.string(),
  wallet: z.string(),
  systemWallet: z.string(),
  lane: z.string().nullable(),
});

/// The relay fee that a cancel pays from the vault, which the service chose.
export interface RelayFee {
  lamports: bigint;
  recipient: string;
}

const LAMPORTS_PER_SOL = 1_000_000_000n;
const SOL_DECIMALS = 9;

/// An amount of SOL as the text renders it: the whole part, then the fraction without trailing zeros.
function solText(lamports: bigint): string {
  const fraction = (lamports % LAMPORTS_PER_SOL)
    .toString()
    .padStart(SOL_DECIMALS, "0")
    .replace(/0+$/, "");
  const whole = (lamports / LAMPORTS_PER_SOL).toString();

  return fraction === "" ? whole : `${whole}.${fraction}`;
}

/// The text that the verifier checks for a cancel, as `vector_cancel_message` renders it. A relayed
/// cancel has the `Relay:` line before the network.
export function cancelText(
  cluster: string,
  nonce: Uint8Array,
  lane: string | null = null,
  relay: RelayFee | null = null
): string {
  const line =
    lane === null ? "cancel every unsent text" : `cancel every unsent text in lane ${lane}`;
  const fee = relay === null ? "" : `\nRelay: ${solText(relay.lamports)} SOL to ${relay.recipient}`;

  return `${line}${fee}\nNetwork: ${NETWORK_NAMES[cluster] ?? cluster}\nNonce: ${base58(nonce)}`;
}

/// The main nonce of the Vector account, which is the first 32 bytes of its data.
async function mainNonce(wallet: string): Promise<Uint8Array> {
  const account = await accountInfo(wallet);
  if (account === null || account.owner !== VECTOR_PROGRAM)
    return fail({ kind: "wallet", reason: "This is not a Bunker wallet." });

  return fromBase64(account.data[0]).subarray(0, 32);
}

/// Cancels every unsent text of the session's account. The relay sends it when the wallet's scope
/// and the verifier admit that, and the owner's wallet sends it otherwise. Answers the signature of
/// the Verify.
export async function cancelUnsentTexts(session: Session): Promise<string> {
  try {
    return await cancelWith(session, true);
  } catch (error) {
    if (error instanceof DevnetError && refusesRelay(error.failure))
      return cancelWith(session, false);

    throw error;
  }
}

/// The phrase that the service's refusal of a relayed cancel ends with.
export const UNPAID_CANCEL_HINT = "send an unpaid cancel";

const refusesRelay = (failure: DevnetFailure): boolean =>
  failure.kind === "service" && failure.message.includes(UNPAID_CANCEL_HINT);

async function cancelWith(session: Session, relay: boolean): Promise<string> {
  const { wallet, postQuantum } = session;
  const route = routeOf(session.owner, postQuantum);
  const payer = postQuantum?.payer.address ?? session.owner.address;
  const prepared = await serviceCall(() =>
    servicePost(
      "/v1/vector-wallets/cancel",
      { wallet: wallet.address, lane: null, ...(relay ? { relay } : { payer }) },
      Prepared
    )
  );
  if (
    prepared.wallet !== wallet.address ||
    prepared.systemWallet !== wallet.vault ||
    prepared.signer !== route.owner ||
    prepared.lane !== null
  )
    return fail({ kind: "wallet", reason: "The service returned a cancel of another wallet." });

  const reviewed = await reviewedCancel(session, prepared.message, wallet);
  if (relay !== (reviewed.relay !== null) || (!relay && reviewed.feePayer !== payer))
    return fail({ kind: "wallet", reason: "The service returned a cancel with another payer." });

  if (reviewed.relay !== null && reviewed.relay.lamports > MAX_RELAY_LAMPORTS)
    return fail({
      kind: "wallet",
      reason: `The relay fee is above the page's limit of ${MAX_RELAY_LAMPORTS} lamports.`,
    });

  const text = cancelText(CLUSTER, await mainNonce(wallet.address), null, reviewed.relay);
  if (prepared.text !== text)
    return fail({ kind: "wallet", reason: "The service returned another cancel text." });

  const signed = await signOwnerText(session.owner, text);
  const submitted = await submitText(prepared.preview, signed);
  if (relay) return landedByRelay(submitted.signature);

  const landed = await landUnrelayed(session, submitted, {
    prepared: prepared.message,
    signed,
    setups: [[]],
  });

  return landed.at(-1) ?? fail({ kind: "wallet", reason: "The cancel did not land." });
}

async function landedByRelay(signature: string | null): Promise<string> {
  if (signature === null) return fail({ kind: "wallet", reason: "The relay sent no cancel." });

  await confirm(signature);

  return signature;
}

/// The transaction of the service's cancel, read in the page. It refuses a transaction that does more
/// than move the nonce and pay the relay fee.
async function reviewedCancel(session: Session, message: string, wallet: VectorWallet) {
  try {
    return await reviewVectorCancel({
      verifier:
        routeOf(session.owner, session.postQuantum).scheme === "ed25519"
          ? ED25519_VERIFIER
          : ML_DSA_44_VERIFIER,
      wallet: wallet.address,
      systemWallet: wallet.vault,
      lane: null,
      message: fromBase64(message),
    });
  } catch (error) {
    if (error instanceof VectorCancelRefused)
      return fail({ kind: "wallet", reason: `The page refused the cancel: ${error.message}` });

    throw error;
  }
}
