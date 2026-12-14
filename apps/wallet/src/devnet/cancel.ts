// The owner's cancel of every text that has not run. It moves the Vector account's main nonce. Each
// lane's text hashes the main nonce, so no text that the owner signed before the cancel can run. The
// verifier refuses anything else that runs as the account, so the page checks only the text. The
// owner's wallet pays, because the relay takes its fee only from an intent.

import { base58, fromBase64 } from "@sdp/intents-client/encoding";
import { z } from "zod";

import { CLUSTER } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import { landUnrelayed } from "@/devnet/intent";
import { signOwnerText } from "@/devnet/owner";
import { routeOf } from "@/devnet/payer";
import { accountInfo } from "@/devnet/rpc";
import { serviceCall } from "@/devnet/service-call";
import { servicePost } from "@/devnet/service-http";
import type { Session } from "@/devnet/session";
import { submitText, VECTOR_PROGRAM } from "@/devnet/vector";

const NETWORK_NAMES: Record<string, string> = {
  mainnet: "Mainnet",
  devnet: "Devnet",
  testnet: "Testnet",
};

const Prepared = z.object({
  preview: z.string(),
  text: z.string(),
  signer: z.string(),
  wallet: z.string(),
  systemWallet: z.string(),
  lane: z.string().nullable(),
});

/// The text that the verifier checks for a cancel, as `vector_cancel_message` renders it.
export function cancelText(cluster: string, nonce: Uint8Array, lane: string | null = null): string {
  const line =
    lane === null ? "cancel every unsent text" : `cancel every unsent text in lane ${lane}`;

  return `${line}\nNetwork: ${NETWORK_NAMES[cluster] ?? cluster}\nNonce: ${base58(nonce)}`;
}

/// The main nonce of the Vector account, which is the first 32 bytes of its data.
async function mainNonce(wallet: string): Promise<Uint8Array> {
  const account = await accountInfo(wallet);
  if (account === null || account.owner !== VECTOR_PROGRAM)
    return fail({ kind: "wallet", reason: "The wallet is not a Vector account." });

  return fromBase64(account.data[0]).subarray(0, 32);
}

/// Cancels every unsent text of the session's account. Answers the signature of the Verify.
export async function cancelUnsentTexts(session: Session): Promise<string> {
  const { wallet, postQuantum } = session;
  const route = routeOf(session.owner, postQuantum);
  const payer = postQuantum?.payer.address ?? session.owner.address;
  const prepared = await serviceCall(() =>
    servicePost(
      "/v1/vector-wallets/cancel",
      { wallet: wallet.address, lane: null, payer },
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

  const text = cancelText(CLUSTER, await mainNonce(wallet.address));
  if (prepared.text !== text)
    return fail({ kind: "wallet", reason: "The service returned another cancel text." });

  const signature = await signOwnerText(session.owner, text);
  const landed = await landUnrelayed(session, await submitText(prepared.preview, signature));

  return landed.at(-1) ?? fail({ kind: "wallet", reason: "The cancel did not land." });
}
