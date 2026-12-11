// Bunker mode: the browser wallet signs the text of each intent, never a transaction. The funds sit
// in the bunker's vault, a PDA. A local wallet or Kora pays the network fees. The request
// names the vault as its wallet. The service resolves the signing authority from chain state.

import { type Connected, signMessage } from "@sdp/intents-client/browser-wallet";
import { base58, fromBase64 } from "@sdp/intents-client/encoding";
import { OWNER_ED25519 } from "@sdp/intents-client/owner-signature";
import type { Bunker, SignedText } from "@sdp/intents-client/service";
import { createStore } from "@sdp/intents-client/store";
import { api } from "@/api";
import {
  approveBunkerRelay,
  bunkerAddresses,
  checkOwnerSignature,
  ownedBunkers,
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
/// before it continues, because a wallet that signs other bytes would only fail onchain. `bunker`
/// is the bunker that the text runs, or `null` for an open.
export async function signText(
  connected: Connected,
  text: string,
  bunker: string | null
): Promise<SignedText> {
  const signed = await signMessage(connected, new TextEncoder().encode(text));

  return checkOwnerSignature(connected, text, signed, bunker);
}

/// The key that signs the `open` of one bunker, which its public key names. The private key cannot
/// be exported.
interface CreateKey {
  address: string;
  sign: (message: Uint8Array) => Promise<Uint8Array>;
}

async function newCreateKey(): Promise<CreateKey> {
  const keys = await crypto.subtle.generateKey("Ed25519", false, ["sign", "verify"]);
  const address = base58(new Uint8Array(await crypto.subtle.exportKey("raw", keys.publicKey)));

  return {
    address,
    sign: async (message) =>
      new Uint8Array(
        await crypto.subtle.sign("Ed25519", keys.privateKey, Uint8Array.from(message))
      ),
  };
}

/// An owner's open that has not landed. A retry reuses its create key, so a lost answer opens no
/// second bunker, and a concurrent call joins it.
const opening = new Map<string, { createKey: CreateKey; running: Promise<Bunker> | null }>();

/// The owner's first bunker, with the addresses that the page derives itself. The service's answer
/// must name the same ones, so a service cannot have the page label another address as the owner's.
/// An owner whose key account lists no bunker opens one with the wallet's signature of its open text.
export async function bunkerOf(connected: Connected): Promise<Bunker> {
  const owner = connected.account.address;
  const [owned] = await ownedBunkers(owner, OWNER_ED25519);
  if (owned !== undefined) {
    opening.delete(owner);

    return servedBunker(owned.bunker);
  }

  const pending = opening.get(owner) ?? { createKey: await newCreateKey(), running: null };
  opening.set(owner, pending);
  pending.running ??= openBunker(connected, pending.createKey).finally(() => {
    pending.running = null;
  });

  return pending.running;
}

async function servedBunker(bunker: string): Promise<Bunker> {
  const [served, derived] = await Promise.all([api.bunker(bunker), bunkerAddresses({ bunker })]);
  if (served.bunker !== derived.bunker || served.vault !== derived.vault) {
    throw new Error("The service names another vault than the bunker derives.");
  }

  return served;
}

async function openBunker(connected: Connected, createKey: CreateKey): Promise<Bunker> {
  const owner = connected.account.address;
  const derived = await bunkerAddresses({ createKey: createKey.address });
  const served = await servedBunker(derived.bunker);
  const wallets = await api.wallets();
  const payer =
    wallets.find((wallet) => wallet.name === "alice")?.address ?? (served.relay ? null : undefined);
  if (payer === undefined) throw new Error("No fee payer is available for wallet setup.");

  const request = { createKey: createKey.address, owner, feePayer: payer };
  const asked = await api.createBunkerWallet({ ...request, open: null });
  if (asked.openText === null) throw new Error("The service names no open text.");

  const open = {
    ownerKind: OWNER_ED25519,
    ...(await signedOpen(connected, createKey.address, derived.vault, asked.openText)),
  };
  const created = await api.createBunkerWallet({ ...request, open });
  if (created.wallet.address !== derived.vault) {
    throw new Error("The wallet setup names another vault.");
  }

  if (created.transaction === null) throw new Error("The service sent no open to sign.");

  const message = fromBase64(created.transaction.messageBytes);
  const feePayer = payer ?? served.relay?.feePayer;
  if (feePayer === undefined) throw new Error("No fee payer is available for wallet setup.");

  const reviewed = await reviewTransaction(message, {
    kind: "open",
    owner,
    vault: derived.vault,
    cluster: "mainnet",
    feePayer,
    createKey: createKey.address,
    ...open,
  });
  const signature = base58(await createKey.sign(reviewed.message()));
  if (payer === null) {
    await api.createBunkerWallet({
      ...request,
      open,
      createKeySigned: { messageBytes: created.transaction.messageBytes, signature },
    });
  } else {
    // The local wallet pays a co-signed open only with the owner's approval of it.
    const approval = { owner, vault: derived.vault, signature: open.signature, commitment: null };
    const approved = await approveBunkerRelay(reviewed.message(), [approval]);
    if (approved === null) throw new Error("The open is no bunker relay.");

    await api.send(approved, [{ address: createKey.address, signature }]);
  }

  await waitForRegistration(derived.bunker);

  return servedBunker(derived.bunker);
}

/// The wallet's signature of the open text that the page renders. The service's text must be the
/// same, so a service cannot have the wallet sign another text as an open.
async function signedOpen(
  connected: Connected,
  createKey: string,
  vault: string,
  served: string
): Promise<SignedText> {
  const owner = connected.account.address;
  const review = await reviewOwnerAuthorization(
    { kind: "open", owner, vault, cluster: "mainnet", createKey },
    served
  );

  return signText(connected, review.consume(owner), null);
}

async function waitForRegistration(bunker: string): Promise<void> {
  for (let attempt = 0; attempt < 40; attempt++) {
    if ((await api.bunker(bunker)).walletRegistered) return;

    await new Promise((resolve) => setTimeout(resolve, 100));
  }

  throw new Error("The wallet registration has not appeared yet.");
}

/// A plan of one `bunker/settings.configure` for the bunker's vault. The vault signs through the
/// bunker, and the owner signs the text. The change cancels every unsent text.
export function configureRequest(
  bunker: Pick<Bunker, "vault" | "relay">,
  feePayer: string,
  maxMessageAgeSeconds: number
) {
  return bunkerSettingsRequest(bunker, feePayer, {
    interface: "bunker/settings.configure@^1",
    implementation: "bunker/bunker.settings.configure@^1",
    inputs: { vault: bunker.vault, maxMessageAgeSeconds },
  });
}

export const PLAYGROUND_SCOPE_ENTRY = "org:chewing.glass";

export function allowPlaygroundRequest(bunker: Pick<Bunker, "vault" | "relay">, feePayer: string) {
  return bunkerSettingsRequest(bunker, feePayer, {
    interface: "bunker/scope.widen@^1",
    implementation: "bunker/bunker.scope.widen@^1",
    inputs: { vault: bunker.vault, add: [PLAYGROUND_SCOPE_ENTRY], mode: "scoped" },
  });
}

function bunkerSettingsRequest(
  bunker: Pick<Bunker, "vault" | "relay">,
  feePayer: string,
  intent: { interface: string; implementation: string; inputs: object }
) {
  return {
    spec: "sdp-intents@2",
    kind: "plan",
    wallet: { address: bunker.vault, type: "bunker" },
    ...(bunker.relay
      ? { execution: { type: "relay", relay: "local-kora" } }
      : { payers: { fee: feePayer, rent: bunker.vault } }),
    intents: [intent],
  };
}
