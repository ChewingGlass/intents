// The calls of an owner rotation. The new key signs a test message before it owns anything. The
// `bunker/owner.set` intent then moves the bunker to it.

import { base58, toBase64 } from "@sdp/intents-client/encoding";
import { OWNER_ED25519 } from "@sdp/intents-client/owner-signature";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";
import { getWallets } from "@wallet-standard/app";
import type { UiWallet } from "@wallet-standard/ui";
import { z } from "zod";
import { runAdminIntent } from "@/devnet/admin-intent";
import { servedBunker } from "@/devnet/bunker";
import { service } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import { mlDsa44KeyRegistered } from "@/devnet/ml-dsa-44-key-account";
import type { OwnerKind, OwnerSigner } from "@/devnet/owner";
import { SIGN_OWNER_TEXT, type SignOwnerTextInput } from "@/devnet/owner-text-wallet";
import { serviceCall } from "@/devnet/service-call";
import type { Session } from "@/devnet/session";
import { checkOwnerSignature } from "@/devnet/verifier";
import { connectWallet, ownerOf, walletClient } from "@/devnet/wallets";
import { type OwnerKeyEnrolled, promoteNextKey, walletNameOf } from "@/onboarding/owner-key";

const SignedAnswers = z
  .array(z.object({ signature: z.instanceof(Uint8Array), signedMessage: z.instanceof(Uint8Array) }))
  .min(1);

const TEST_MESSAGE = "Rotation test: this key can sign. The message moves nothing.";

/// The key that a rotation moves the bunker to: the post-quantum key in this browser's `next`
/// slot, or the Ed25519 key of a Solana wallet.
export type NewOwner =
  | { kind: "postQuantum"; enrolled: OwnerKeyEnrolled }
  | { kind: "wallet"; signer: OwnerSigner };

const SET_OWNER_IMPLEMENTATION: Record<OwnerKind, string> = {
  [OWNER_ED25519]: "bunker/bunker.owner.set.ed25519@^1",
  [OWNER_ML_DSA_44]: "bunker/bunker.owner.set.mlDsa44@^1",
};

export function newOwnerKey(newOwner: NewOwner): { kind: OwnerKind; address: string } {
  return newOwner.kind === "postQuantum"
    ? { kind: OWNER_ML_DSA_44, address: base58(newOwner.enrolled.key.identity) }
    : { kind: newOwner.signer.kind, address: newOwner.signer.address };
}

/// Connects the Solana wallet `picked` beside the owner's wallet. The wallet that the page
/// remembers stays the owner's until the bunker moves.
export async function walletAsNewOwner(picked: UiWallet): Promise<NewOwner> {
  const { name } = picked;
  const wallet =
    getWallets()
      .get()
      .find((candidate) => candidate.name === name) ??
    fail({ kind: "wallet", reason: `${name} is not registered in this page.` });
  const feature: unknown = Reflect.get(wallet.features, "standard:connect");
  const connect: unknown =
    typeof feature === "object" && feature !== null ? Reflect.get(feature, "connect") : null;
  if (typeof connect !== "function")
    return fail({ kind: "wallet", reason: `${name} cannot connect.` });

  await Reflect.apply(connect, feature, []);
  const account =
    wallet.accounts[0] ?? fail({ kind: "wallet", reason: `${name} connected no account.` });

  const signer = ownerOf({
    signer: null,
    account: { address: account.address, publicKey: account.publicKey },
    wallet: { name, features: picked.features },
  });
  if (signer.kind !== OWNER_ED25519)
    return fail({ kind: "wallet", reason: `${name} does not sign with an Ed25519 key.` });

  return { kind: "wallet", signer };
}

/// Registers the key account of the new key where it is missing. `set_owner` needs a complete one.
async function registerNewKey(newOwner: OwnerKeyEnrolled): Promise<string> {
  const owner = base58(newOwner.key.identity);
  if (!(await mlDsa44KeyRegistered(owner)))
    await serviceCall(() =>
      service.registerOwnerKey(OWNER_ML_DSA_44, owner, toBase64(newOwner.key.publicKey))
    );

  return owner;
}

/// Asks the new key to sign a message, and checks the signature as the verifier checks an owner's.
/// The bunker changes owner only after the new key proves that it can sign.
export async function signRotationTestMessage(newOwner: NewOwner): Promise<void> {
  if (newOwner.kind === "postQuantum") return signPostQuantumTestMessage(newOwner.enrolled);

  const { signer } = newOwner;
  const signed = await signer.sign(TEST_MESSAGE);
  await checkOwnerSignature(signer, TEST_MESSAGE, signed, null);
}

/// Registers the new key first, so the check reads its key account onchain.
async function signPostQuantumTestMessage(newOwner: OwnerKeyEnrolled): Promise<void> {
  const owner = await registerNewKey(newOwner);
  const name = await walletNameOf("next");
  const wallet =
    getWallets()
      .get()
      .find((candidate) => candidate.name === name) ??
    fail({ kind: "wallet", reason: `${name} is not registered in this page.` });
  const feature: unknown = Reflect.get(wallet.features, SIGN_OWNER_TEXT);
  const signOwnerText: unknown =
    typeof feature === "object" && feature !== null ? Reflect.get(feature, "signOwnerText") : null;
  const account = wallet.accounts[0];
  if (typeof signOwnerText !== "function" || account === undefined)
    return fail({ kind: "wallet", reason: `${name} cannot sign owner texts.` });

  const input: SignOwnerTextInput = {
    account,
    message: new TextEncoder().encode(TEST_MESSAGE),
  };
  const answer = SignedAnswers.safeParse(await Reflect.apply(signOwnerText, feature, [input]));
  if (!answer.success) return fail({ kind: "wallet", reason: `${name} returned no signature.` });

  const signed = answer.data[0];
  if (signed === undefined)
    return fail({ kind: "wallet", reason: `${name} returned no signature.` });

  await checkOwnerSignature({ wallet: { name }, address: owner }, TEST_MESSAGE, signed, null);
}

/// Runs the `bunker/owner.set` intent that moves the bunker to `newOwner`. The implementation is the
/// one of the new owner's kind. An ML-DSA-44 key needs its complete key account first. Returns the
/// signature of the landed transaction.
export async function submitSetOwner(session: Session, newOwner: NewOwner): Promise<string> {
  const { kind, address } = newOwnerKey(newOwner);

  return runAdminIntent(session, {
    interface: "bunker/owner.set@^1",
    implementation: SET_OWNER_IMPLEMENTATION[kind],
    inputs: { vault: session.bunker.vault, owner: address },
  });
}

/// Connects the page as the new owner. A post-quantum key moves from this browser's `next` slot to
/// its `current` one. The bunker is the same, and its owner is the new key.
export async function reconnectAsNewOwner(session: Session, newOwner: NewOwner): Promise<Session> {
  const name =
    newOwner.kind === "postQuantum" ? await walletNameOf("next") : newOwner.signer.wallet.name;
  const wallet = walletClient.wallet
    .getState()
    .wallets.find((candidate) => candidate.name === name);
  if (wallet === undefined)
    return fail({ kind: "wallet", reason: `${name} is not registered in this page.` });

  const owner = await connectWallet(wallet);
  if (owner.address !== newOwnerKey(newOwner).address)
    return fail({
      kind: "wallet",
      reason: `${name} connected another account than the new owner.`,
    });

  if (newOwner.kind === "postQuantum") await promoteNextKey();

  return { owner, bunker: await servedBunker(session.bunker.bunker) };
}
