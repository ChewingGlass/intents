// The calls of an owner rotation. The new key signs a test message before it owns anything. The
// `bunker/owner.set` intent then moves the bunker to it.

import { base58, toBase64 } from "@sdp/intents-client/encoding";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";
import { getWallets } from "@wallet-standard/app";
import { z } from "zod";
import { runAdminIntent } from "@/devnet/admin-intent";
import { servedBunker } from "@/devnet/bunker";
import { service } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import { mlDsa44KeyRegistered } from "@/devnet/ml-dsa-44-key-account";
import { SIGN_OWNER_TEXT, type SignOwnerTextInput } from "@/devnet/owner-text-wallet";
import { serviceCall } from "@/devnet/service-call";
import type { Session } from "@/devnet/session";
import { checkOwnerSignature } from "@/devnet/verifier";
import { connectWallet, walletClient } from "@/devnet/wallets";
import { type OwnerKeyEnrolled, promoteNextKey, walletNameOf } from "@/onboarding/owner-key";

const SignedAnswers = z
  .array(z.object({ signature: z.instanceof(Uint8Array), signedMessage: z.instanceof(Uint8Array) }))
  .min(1);

const TEST_MESSAGE = "Rotation test: this key can sign. The message moves nothing.";

/// Registers the key account of the new key where it is missing. `set_owner` needs a complete one.
async function registerNewKey(newOwner: OwnerKeyEnrolled): Promise<string> {
  const owner = base58(newOwner.key.identity);
  if (!(await mlDsa44KeyRegistered(owner)))
    await serviceCall(() =>
      service.registerOwnerKey(OWNER_ML_DSA_44, owner, toBase64(newOwner.key.publicKey))
    );

  return owner;
}

/// Registers the new key, asks it to sign a message, and checks the signature against the key
/// account onchain. The bunker changes owner only after the new key proves that it can sign.
export async function signRotationTestMessage(newOwner: OwnerKeyEnrolled): Promise<void> {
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
/// one of the new owner's kind, and the bunker needs the new key's complete key account first.
/// Returns the signature of the landed transaction.
export async function submitSetOwner(
  session: Session,
  newOwner: OwnerKeyEnrolled
): Promise<string> {
  return runAdminIntent(session, {
    interface: "bunker/owner.set@^1",
    implementation: "bunker/bunker.owner.set.mlDsa44@^1",
    inputs: { vault: session.bunker.vault, owner: base58(newOwner.key.identity) },
  });
}

/// Connects the page as the new owner, which is the `next` key of this browser, and makes it the
/// `current` one. The bunker is the same, and its owner is the new key.
export async function reconnectAsNewOwner(session: Session): Promise<Session> {
  const name = await walletNameOf("next");
  const wallet = walletClient.wallet
    .getState()
    .wallets.find((candidate) => candidate.name === name);
  if (wallet === undefined)
    return fail({ kind: "wallet", reason: `${name} is not registered in this page.` });

  const owner = await connectWallet(wallet);
  await promoteNextKey();

  return { owner, bunker: await servedBunker(session.bunker.bunker) };
}
