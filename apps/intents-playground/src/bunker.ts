// Bunker mode: the browser wallet owns a Vector wallet and signs the text of each intent, never a
// transaction that spends. The Vector wallet's system wallet holds the funds. The owner also pays
// the network fee, so the owner's wallet signs the one transaction that carries the signed text.

import {
  type Connected,
  DEVNET_CHAIN,
  signedTransaction,
  signMessage,
  signTransaction,
} from "@intents/client/browser-wallet";
import { fromBase64, toBase64 } from "@intents/client/encoding";
import { vectorEnvelope } from "@intents/client/owner-signature";
import { createStore } from "@intents/client/store";
import {
  type ConfirmedWallet,
  discoverConfirmedWallets,
  startsAutomatically,
} from "@intents/client/vector-confirmed-wallet";
import {
  DEVNET_VECTOR_PROGRAMS,
  type ExpectedInstruction,
  reviewVectorCreate,
} from "@intents/client/vector-create-review";
import { followSetup } from "@intents/client/vector-follow-setup";
import {
  createVectorWallet,
  type PreparedVectorIntent,
  prepareVectorIntent,
  submitVectorIntent,
} from "@intents/client/vector-routes";
import { reviewVectorSubmit } from "@intents/client/vector-submit-review";
import type { ReviewedVectorText } from "@intents/verifier";
import { readAccount, SIGNING_RPC } from "@/rpc";
import { sendAndConfirm } from "@/vector-send";
import { verifier } from "@/verifier";

const SERVICE = "/api";
const BUNKER_MODE_KEY = "intents-playground.bunkerMode";
const RECORDED_LIMIT = 50;
const WALLET_INDEX = 0;

/// The Vector wallet that Bunker mode acts through. `systemWallet` is the address that funds sit in.
export type Bunker = Pick<ConfirmedWallet, "address" | "systemWallet" | "scope">;

/// Whether the browser wallet acts through its Vector wallet. The browser keeps it across reloads,
/// and it starts off where the browser keeps nothing.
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

function recordedKey(owner: string): string {
  return `intents:vector-wallets:${owner}`;
}

/// The Vector wallets that this browser created or used for `owner`. The Vector panel shares the list.
export function recordedWallets(owner: string): string[] {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(recordedKey(owner)) ?? "[]");

    return Array.isArray(stored)
      ? stored.filter((entry): entry is string => typeof entry === "string")
      : [];
  } catch {
    return [];
  }
}

function recordWallet(owner: string, wallet: string): void {
  const rest = recordedWallets(owner).filter((entry) => entry !== wallet);

  try {
    localStorage.setItem(
      recordedKey(owner),
      JSON.stringify([wallet, ...rest].slice(0, RECORDED_LIMIT))
    );
  } catch {
    // The page works without storage.
  }
}

/// The owner's first Vector wallet that starts without a choice. The owner creates one with one
/// transaction when none exists. A migrated wallet starts here after its first use in the panel.
export async function bunkerOf(connected: Connected): Promise<Bunker> {
  const owner = connected.account.address;
  const chain = { verifier: await verifier(), readAccount, cluster: "devnet" };
  const recorded = recordedWallets(owner);
  const found = await discoverConfirmedWallets(SERVICE, chain, owner, recorded);
  const first = found.find((wallet) => startsAutomatically(wallet, recorded));
  if (first !== undefined) return first;

  const created = await createVectorWallet(SERVICE, {
    owner,
    payer: owner,
    index: WALLET_INDEX,
  });
  if (!("messageBytes" in created)) throw new Error("The owner's key must be an Ed25519 key.");

  const reviewed = await reviewVectorCreate(chain.verifier, {
    programs: DEVNET_VECTOR_PROGRAMS,
    owner: { scheme: "ed25519", key: owner },
    follows: null,
    index: WALLET_INDEX,
    payer: owner,
    fundLamports: null,
    messages: [created.messageBytes],
  });
  if (
    reviewed.wallet !== created.wallet ||
    reviewed.systemWallet !== created.systemWallet ||
    reviewed.scope !== created.scope
  ) {
    throw new Error("The service named another wallet than the key derives.");
  }

  await sendOwnerTransaction(connected, created.messageBytes);
  recordWallet(owner, created.wallet);

  return {
    address: reviewed.wallet,
    systemWallet: reviewed.systemWallet,
    scope: reviewed.scope,
  };
}

/// The text that the owner signs, with the browser's review of it.
export interface PreparedText {
  prepared: PreparedVectorIntent;
  reviewed: ReviewedVectorText;
  /// The instructions that the service can run before the `Verify`.
  setup: ExpectedInstruction[];
}

/// Asks the service for the text of `plan`, then reviews the text against the chain through the
/// page's own RPC. The service's answer must name the same wallet and the same signer.
export async function prepareText(
  connected: Connected,
  bunker: Bunker,
  plan: object
): Promise<PreparedText> {
  const signer = connected.account.address;
  const prepared = await prepareVectorIntent(SERVICE, { wallet: bunker.address, plan });
  if (
    prepared.wallet !== bunker.address ||
    prepared.systemWallet !== bunker.systemWallet ||
    prepared.signer !== signer
  ) {
    throw new Error("The returned text names a different wallet.");
  }

  const reviewed = await (await verifier()).reviewVectorText(
    {
      cluster: DEVNET_CHAIN.replace(/^solana:/, ""),
      wallet: bunker.address,
      signer,
      plan,
      relay: false,
      text: prepared.text,
      message: prepared.message,
    },
    SIGNING_RPC
  );
  if (reviewed.systemWallet !== bunker.systemWallet) {
    throw new Error("The reviewed text names a different wallet.");
  }

  const setup = await followSetup(await verifier(), readAccount, {
    registry: DEVNET_VECTOR_PROGRAMS.registry,
    plan,
    payer: signer,
    systemWallet: bunker.systemWallet,
  });

  return { prepared, reviewed, setup };
}

/// What the service answered to the signed text.
export interface SignedText {
  signature: string;
  /// The off-chain message header that the wallet signed around the text, or `null` for the raw text.
  envelope: string | null;
  messageBytes: string;
}

/// The wallet signs the reviewed text, and the service builds the transaction that runs it.
/// Throws when that transaction is not the reviewed one with the owner's signature.
export async function signText(connected: Connected, text: PreparedText): Promise<SignedText> {
  const signed = await signMessage(connected, new TextEncoder().encode(text.reviewed.text));
  const envelope =
    vectorEnvelope(await verifier(), connected.account.address, text.reviewed.text, signed) ?? null;
  const signature = toBase64(signed.signature);
  const submitted = await submitVectorIntent(SERVICE, {
    preview: text.prepared.preview,
    signature,
    ...(envelope === null ? {} : { envelope }),
  });
  if (
    submitted.messageBytes === undefined ||
    (submitted.coSigners ?? []).length > 0 ||
    submitted.signatureBufferMessages !== undefined
  ) {
    throw new Error("The playground sends only a text that the owner pays for alone.");
  }

  reviewVectorSubmit({
    prepared: text.prepared.message,
    submitted: submitted.messageBytes,
    signature: signed.signature,
    envelope: envelope === null ? new Uint8Array() : fromBase64(envelope),
    signatureBuffer: null,
    setups: [text.setup],
  });

  return { signature, envelope, messageBytes: submitted.messageBytes };
}

/// The owner's wallet signs the transaction that carries the text, and the page sends it.
export async function sendOwnerTransaction(
  connected: Connected,
  messageBytes: string
): Promise<string> {
  const message = fromBase64(messageBytes);
  const signature = await signTransaction(connected, message, [], DEVNET_CHAIN);
  const transaction = signedTransaction(message, [
    { address: connected.account.address, signature },
  ]);
  if (transaction === null) throw new Error("The transaction needs another signer.");

  return sendAndConfirm(transaction);
}
