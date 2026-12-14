// An ML-DSA-44 owner's Vector account. The ML-DSA-44 text verifier (`programs/text-mldsa44`) holds
// the 1,312-byte key in the account's identity, so no key account exists beside it. The routes take
// `scheme: "mlDsa44"`. They support no relay, so the page's payer signs and lands each message.

import { toBase64 } from "@sdp/intents-client/encoding";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";

import { fail } from "@/devnet/errors";
import {
  DEFAULT_WALLET_SCOPE,
  type NewWalletScope,
  openFirstWalletUnder,
} from "@/devnet/new-wallet";
import type { OwnerSigner } from "@/devnet/owner";
import { keptPayer } from "@/devnet/payer";
import { accountToStart, findWallets, type Session } from "@/devnet/session";
import { rememberActiveWallet } from "@/devnet/wallet-records";

/// Opens or finds the Vector account of an ML-DSA-44 owner, and the session that acts as it. The
/// scope of `choice` applies to a new account. The vault stays unfunded until the next connect,
/// which asks for its float, except for the rent of custom entries.
export async function openPostQuantumWallet(
  owner: OwnerSigner,
  publicKey: Uint8Array,
  choice: NewWalletScope = DEFAULT_WALLET_SCOPE
): Promise<Session> {
  if (owner.kind !== OWNER_ML_DSA_44)
    return fail({ kind: "wallet", reason: "This owner does not hold an ML-DSA-44 key." });

  const postQuantum = { publicKey: toBase64(publicKey), payer: await keptPayer() };
  const found = await findWallets(owner, postQuantum);
  const existing = accountToStart(owner, found);
  const opened = await openFirstWalletUnder(owner, choice, postQuantum, existing);
  rememberActiveWallet(owner.address, opened.wallet.address);

  return { ...opened, wallets: existing === null ? opened.wallets : found };
}
