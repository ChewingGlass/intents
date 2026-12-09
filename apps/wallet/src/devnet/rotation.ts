// The calls of an owner rotation. The new key signs a test message before it owns anything. The
// `set_owner` intent waits for the admin intents, and fails with `NotWiredError` until then.

import { base58, toBase64 } from "@sdp/intents-client/encoding";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";
import { getWallets } from "@wallet-standard/app";
import { z } from "zod";

import { service } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import { mlDsa44KeyRegistered } from "@/devnet/ml-dsa-44-key-account";
import { NotWiredError } from "@/devnet/not-wired";
import { SIGN_OWNER_TEXT, type SignOwnerTextInput } from "@/devnet/owner-text-wallet";
import type { SubmittedRevocation } from "@/devnet/revocation";
import { serviceCall } from "@/devnet/service-call";
import type { Session } from "@/devnet/session";
import { checkOwnerSignature } from "@/devnet/verifier";
import { type OwnerKeyEnrolled, walletNameOf } from "@/onboarding/owner-key";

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
  const name = walletNameOf("next");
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

/// Signs and submits the `set_owner` intent that moves the bunker to `newOwner`.
export async function submitSetOwner(
  _session: Session,
  _newOwner: OwnerKeyEnrolled
): Promise<SubmittedRevocation> {
  throw new NotWiredError("The set owner intent");
}
