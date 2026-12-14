// An owner rotation by Vector `Migrate`. The current owner signs the text of the
// `chewing.glass/vector.migrate` intent, which moves the account to a new Ed25519 key and keeps its
// address, its vault and its scope. The account's key cannot sign a test message with the new key,
// so the page asks the new key for one first, and builds the `Migrate` only when it verifies.

import { verifySignature } from "@sdp/intents-client/browser-wallet";
import { fromBase58 } from "@sdp/intents-client/encoding";
import { getWallets } from "@wallet-standard/app";
import type { UiWallet } from "@wallet-standard/ui";

import { fail } from "@/devnet/errors";
import { plan, run, signPlanned } from "@/devnet/intent";
import { OWNER_ED25519, type OwnerSigner } from "@/devnet/owner";
import type { Session } from "@/devnet/session";
import { ED25519_VERIFIER, type IdentityScope, identityScopeOf } from "@/devnet/vector";
import { recordWallet, rememberActiveWallet } from "@/devnet/wallet-records";
import { ownerOf } from "@/devnet/wallets";

const TEST_MESSAGE = "Rotation test: this key can sign. The message moves nothing.";

/// Connects the wallet `picked` beside the owner's wallet. The wallet that the page remembers stays
/// the owner's until the migration lands.
export async function walletAsNewOwner(picked: UiWallet): Promise<OwnerSigner> {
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

  return ownerOf({
    signer: null,
    account: { address: account.address, publicKey: account.publicKey },
    wallet: { name, features: picked.features },
  });
}

/// Asks the new key to sign a message, and refuses it unless the signature verifies. The owner
/// moves the account only to a key that proves that it can sign.
export async function signRotationTestMessage(signer: OwnerSigner): Promise<void> {
  if (signer.kind !== OWNER_ED25519)
    return fail({ kind: "wallet", reason: "A Migrate names a 32-byte Ed25519 key." });

  const message = new TextEncoder().encode(TEST_MESSAGE);
  const { signature, signedMessage } = await signer.sign(TEST_MESSAGE);
  const same =
    signedMessage.length === message.length &&
    signedMessage.every((byte, index) => byte === message[index]);
  if (!same || !(await verifySignature(signer.identity, message, signature)))
    fail({ kind: "wallet", reason: `${signer.wallet.name} did not sign the test message.` });
}

/// The `Migrate` intent that moves the session's account to `newOwner`. A shared scope names its
/// account in `scope`. An own scope leaves `scope` out, and the own-scope implementation runs.
export function migrateIntent(
  session: Session,
  newOwner: string,
  scope: IdentityScope = identityScopeOf(session.wallet.scope)
) {
  const { wallet } = session;
  const inputs = {
    vector: wallet.address,
    verifier: ED25519_VERIFIER,
    key: newOwner,
    walletIndex: String(wallet.index),
  };

  switch (scope.kind) {
    case "own":
      return {
        interface: "chewing.glass/vector.migrate@^2",
        implementation: "chewing.glass/vector.account.migrateOwn@^1",
        inputs,
      };
    case "shared":
      return {
        interface: "chewing.glass/vector.migrate@^2",
        implementation: "chewing.glass/vector.account.migrate@^2",
        inputs: { ...inputs, scope: scope.address },
      };
    default:
      return scope satisfies never;
  }
}

/// Signs and runs the `Migrate`, and returns the signature of the landed transaction and the session
/// of the new owner. The service records the new key's account for discovery, and so does this page.
export async function migrateOwner(
  session: Session,
  newOwner: OwnerSigner
): Promise<{ signature: string; session: Session }> {
  if (fromBase58(newOwner.address).length !== fromBase58(session.owner.address).length)
    fail({ kind: "wallet", reason: "The new owner is not an Ed25519 key." });

  const planned = await plan(migrateIntent(session, newOwner.address), session, []);
  const signed = await signPlanned(planned, session);
  const ran = await run(planned, session, signed, []);
  const signature =
    ran.signatures.at(-1) ?? fail({ kind: "wallet", reason: "No migration landed." });

  recordWallet(newOwner.address, session.wallet.address);
  rememberActiveWallet(newOwner.address, session.wallet.address);
  const wallet = { ...session.wallet, migrated: true };

  return { signature, session: { owner: newOwner, wallet, wallets: [wallet] } };
}
