// Bunker mode: the browser wallet signs the text of each intent, never a transaction. The funds sit
// in the bunker's vault, a PDA. A local wallet or Kora pays the network fees. The request
// names the vault as its wallet. The service resolves the signing authority from chain state.

import { type Connected, signMessage } from "@sdp/intents-client/browser-wallet";
import { fromBase64 } from "@sdp/intents-client/encoding";
import { OWNER_ED25519 } from "@sdp/intents-client/owner-signature";
import type { Bunker, SignedOpen, SignedText } from "@sdp/intents-client/service";
import { createStore } from "@sdp/intents-client/store";
import { api } from "@/api";
import {
  bunkerAddresses,
  checkOwnerSignature,
  reviewOwnerAuthorization,
  reviewTransaction,
} from "@/verifier";

const BUNKER_MODE_KEY = "intents-playground.bunkerMode";

/// Whether the browser wallet acts through its bunker. The browser keeps it across reloads, and it
/// starts off where the browser keeps nothing.
export const bunkerMode = createStore(readBunkerMode());

bunkerMode.subscribe(() => {
  try {
    localStorage.setItem(BUNKER_MODE_KEY, String(bunkerMode.get()));
  } catch {
    // The browser blocks storage, so the mode lasts until the page reloads.
  }
});

function readBunkerMode(): boolean {
  try {
    return localStorage.getItem(BUNKER_MODE_KEY) === "true";
  } catch {
    return false;
  }
}

/// Whether `request` spends from the vault: a bunker's vault is no key, so only the bunker can sign
/// for it.
export function spendsFrom(request: object, vault: string): boolean {
  return JSON.stringify(request).includes(`"${vault}"`);
}

/// The wallet signs the text, or an off-chain message of it, and the page checks the signature
/// before it continues, because a wallet that signs other bytes would only fail onchain.
export async function signText(connected: Connected, text: string): Promise<SignedText> {
  const signed = await signMessage(connected, new TextEncoder().encode(text));

  return checkOwnerSignature(connected, text, signed);
}

/// The owner's bunker, with the addresses that the page derives itself. The service's answer must
/// name the same ones, so a service cannot have the page label another address as the owner's. A
/// bunker that is not open opens with the wallet's signature of its open text.
export async function bunkerOf(connected: Connected): Promise<Bunker> {
  const owner = connected.account.address;
  const [served, derived] = await Promise.all([api.bunker(owner), bunkerAddresses(owner)]);

  if (served.bunker !== derived.bunker || served.vault !== derived.vault) {
    throw new Error("The service names another bunker than the owner's key derives.");
  }

  if (!served.walletRegistered) {
    const wallets = await api.wallets();
    const payer =
      wallets.find((wallet) => wallet.name === "alice")?.address ??
      (served.relay ? null : undefined);
    if (payer === undefined) throw new Error("No fee payer is available for wallet setup.");

    const asked = await api.createBunkerWallet(owner, payer);
    const open =
      asked.openText === null ? null : await signedOpen(connected, derived.vault, asked.openText);
    const created = open === null ? asked : await api.createBunkerWallet(owner, payer, open);
    if (created.wallet.address !== derived.vault) {
      throw new Error("The wallet setup names another vault.");
    }

    if (created.transaction !== null) {
      if (payer === null) throw new Error("Sponsored setup returned an unexpected transaction.");

      const reviewed = await reviewTransaction(fromBase64(created.transaction.messageBytes), {
        kind: "registration",
        owner,
        vault: derived.vault,
        cluster: "mainnet",
        feePayer: payer,
        ...open,
      });
      await api.send(reviewed);
      await waitForRegistration(owner);
    }

    return { ...served, walletRegistered: true, bunker: derived.bunker, vault: derived.vault };
  }

  return { ...served, bunker: derived.bunker, vault: derived.vault };
}

/// The wallet's signature of the open text that the page renders. The service's text must be the
/// same, so a service cannot have the wallet sign another text as an open.
async function signedOpen(
  connected: Connected,
  vault: string,
  served: string
): Promise<SignedOpen> {
  const owner = connected.account.address;
  const review = await reviewOwnerAuthorization(
    { kind: "open", owner, vault, cluster: "mainnet" },
    served
  );

  return { ownerKind: OWNER_ED25519, ...(await signText(connected, review.consume(owner))) };
}

async function waitForRegistration(owner: string): Promise<void> {
  for (let attempt = 0; attempt < 40; attempt++) {
    if ((await api.bunker(owner)).walletRegistered) return;

    await new Promise((resolve) => setTimeout(resolve, 100));
  }

  throw new Error("The wallet registration has not appeared yet.");
}

export async function saveBunkerPolicy(
  connected: Connected,
  bunker: Bunker,
  seconds: number
): Promise<void> {
  const wallets = bunker.relay ? [] : await api.wallets();
  const payer = bunker.relay ? null : wallets.find((wallet) => wallet.name === "alice")?.address;
  if (payer === undefined) throw new Error("No fee payer is available.");

  const prepared = await api.prepareWalletSettings(bunker.vault, seconds, payer);
  const { maxMessageAgeSeconds, issuedAt, expiresAt } = prepared.authorization;
  if (maxMessageAgeSeconds !== seconds) {
    throw new Error("The service returned another settings authorization.");
  }

  const owner = connected.account.address;
  const terms = {
    kind: "settings",
    owner,
    vault: bunker.vault,
    cluster: "mainnet",
    maxMessageAgeSeconds: seconds,
    issuedAt,
    expiresAt,
  } as const;
  const review = await reviewOwnerAuthorization(terms, prepared.text);
  const authorization = {
    maxMessageAgeSeconds: seconds,
    issuedAt,
    expiresAt,
    nonce: review.nonce,
    execution: payer === null ? { type: "relay", relay: "local-kora" } : { type: "wallet" },
    ...(payer === null ? {} : { payers: { fee: payer } }),
  };
  const signed = await signText(connected, review.consume(owner));
  const completed = await api.submitWalletSettings(bunker.vault, authorization, signed);
  if (completed.transaction === null) return;
  if (payer === null) throw new Error("Sponsored settings returned an unexpected transaction.");

  const reviewed = await reviewTransaction(fromBase64(completed.transaction.messageBytes), {
    ...terms,
    feePayer: payer,
    ...signed,
  });
  await api.send(reviewed);
}
