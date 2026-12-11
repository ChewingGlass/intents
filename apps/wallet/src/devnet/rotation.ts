// The calls of an owner rotation. The new key signs a test message before it owns anything. The
// `bunker/owner.set` intent then moves the bunker to it, and the new key signs that transaction
// too, because the bunker lists itself under a key only with the key's signature. An ML-DSA-44 key
// cannot sign a transaction, so the new owner is the Ed25519 key of a Solana wallet.

import { OWNER_ED25519 } from "@sdp/intents-client/owner-signature";
import type { NewKey } from "@sdp/intents-command/fill/service";
import { getWallets } from "@wallet-standard/app";
import type { WalletAccount } from "@wallet-standard/base";
import type { UiWallet } from "@wallet-standard/ui";
import { z } from "zod";
import { runAdminIntent } from "@/devnet/admin-intent";
import { servedBunker } from "@/devnet/bunker";
import { fail } from "@/devnet/errors";
import type { OwnerSigner } from "@/devnet/owner";
import type { Session } from "@/devnet/session";
import { checkOwnerSignature } from "@/devnet/verifier";
import { connectWallet, ownerOf, walletClient } from "@/devnet/wallets";

const SIGN_MESSAGE = "solana:signMessage";

const SignedAnswers = z
  .array(z.object({ signature: z.instanceof(Uint8Array), signedMessage: z.instanceof(Uint8Array) }))
  .min(1);

const TEST_MESSAGE = "Rotation test: this key can sign. The message moves nothing.";

/// The key that a rotation moves the bunker to: the Ed25519 key of a Solana wallet. `key` signs the
/// rotation's transaction.
export interface NewOwner {
  signer: OwnerSigner;
  key: NewKey;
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

  return { signer, key: transactionKey(name, wallet.features, account) };
}

/// The new owner as a signer of the relay's transaction. The relay sends a v1 transaction, so the
/// wallet signs the transaction's message through `solana:signMessage`.
function transactionKey(name: string, features: object, account: WalletAccount): NewKey {
  return {
    address: account.address,
    sign: async (transaction) => {
      const feature: unknown = Reflect.get(features, SIGN_MESSAGE);
      const signMessage: unknown =
        typeof feature === "object" && feature !== null
          ? Reflect.get(feature, "signMessage")
          : null;
      if (typeof signMessage !== "function")
        return fail({ kind: "wallet", reason: `${name} cannot sign the transaction.` });

      const message = transaction.message();
      const answer = SignedAnswers.safeParse(
        await Reflect.apply(signMessage, feature, [{ account, message }])
      );
      const signed = answer.success ? answer.data[0] : undefined;
      const sameMessage =
        signed !== undefined &&
        signed.signedMessage.length === message.length &&
        signed.signedMessage.every((byte, index) => byte === message[index]);
      if (signed === undefined || !sameMessage)
        return fail({ kind: "wallet", reason: `${name} did not sign the transaction as given.` });

      return signed.signature;
    },
  };
}

/// Asks the new key to sign a message, and checks the signature as the verifier checks an owner's.
/// The bunker changes owner only after the new key proves that it can sign.
export async function signRotationTestMessage(newOwner: NewOwner): Promise<void> {
  const { signer } = newOwner;
  const signed = await signer.sign(TEST_MESSAGE);
  await checkOwnerSignature(signer, TEST_MESSAGE, signed, null);
}

/// Runs the `bunker/owner.set` intent that moves the bunker to `newOwner`, which signs the
/// transaction. Returns the signature of the landed transaction.
export async function submitSetOwner(session: Session, newOwner: NewOwner): Promise<string> {
  return runAdminIntent(
    session,
    {
      interface: "bunker/owner.set@^1",
      implementation: "bunker/bunker.owner.set.ed25519@^1",
      inputs: { vault: session.bunker.vault, owner: newOwner.signer.address },
    },
    [newOwner.key]
  );
}

/// Connects the page as the new owner. The bunker is the same, and its owner is the new key.
export async function reconnectAsNewOwner(session: Session, newOwner: NewOwner): Promise<Session> {
  const { name } = newOwner.signer.wallet;
  const wallet = walletClient.wallet
    .getState()
    .wallets.find((candidate) => candidate.name === name);
  if (wallet === undefined)
    return fail({ kind: "wallet", reason: `${name} is not registered in this page.` });

  const owner = await connectWallet(wallet);
  if (owner.address !== newOwner.signer.address)
    return fail({
      kind: "wallet",
      reason: `${name} connected another account than the new owner.`,
    });

  return { owner, bunker: await servedBunker(session.bunker.bunker) };
}
