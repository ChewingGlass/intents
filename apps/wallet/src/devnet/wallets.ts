// The person's wallets through @solana/kit-plugin-wallet. It finds each Wallet Standard wallet,
// remembers the one the person connected, and reconnects it without a prompt on the next load.

import { readWalletSignature, type WalletSignature } from "@sdp/intents-client/owner-signature";
import {
  createClient,
  getTransactionDecoder,
  getTransactionEncoder,
  isTransactionModifyingSigner,
} from "@solana/kit";
import { type WalletState, walletWithoutSigner } from "@solana/kit-plugin-wallet";
import { getWallets } from "@wallet-standard/app";

import type { Owner } from "@/devnet/owner";

const SIGN_MESSAGE = "solana:signMessage";

export const walletClient = createClient().use(
  walletWithoutSigner({ chain: "solana:devnet", storageKey: "bunker:wallet" })
);

export type Connection = NonNullable<WalletState["connected"]>;

/// The connected wallet as the owner. Its texts go through the wallet's `solana:signMessage`.
/// The plugin's `signMessage` keeps only the signature, so the owner calls the Wallet Standard
/// wallet itself and keeps the `signedMessage` beside it.
export function ownerOf(connection: Connection): Owner {
  const { account, signer, wallet } = connection;

  return {
    wallet: { name: wallet.name },
    account: { address: account.address, publicKey: Uint8Array.from(account.publicKey) },
    signMessage: (message) => signedByStandardWallet(connection, message),
    signOwnTransaction:
      signer !== null && isTransactionModifyingSigner(signer)
        ? async (wire) => {
            const [signed] = await signer.modifyAndSignTransactions([
              getTransactionDecoder().decode(wire),
            ]);
            if (signed === undefined) throw new Error(`${wallet.name} returned no transaction`);

            return Uint8Array.from(getTransactionEncoder().encode(signed));
          }
        : null,
  };
}

/// `message` signed by the registered wallet behind `connection`, with the bytes that it signed. The
/// wallet gets its own account object, as Wallet Standard asks.
async function signedByStandardWallet(
  connection: Connection,
  message: Uint8Array
): Promise<WalletSignature> {
  const { account, wallet } = connection;
  const standard = getWallets()
    .get()
    .find((registered) => registered.name === wallet.name);
  const standardAccount = standard?.accounts.find((entry) => entry.address === account.address);
  const feature = standard?.features[SIGN_MESSAGE];
  const sign =
    typeof feature === "object" && feature !== null ? Reflect.get(feature, "signMessage") : null;
  if (standardAccount === undefined || typeof sign !== "function")
    throw new Error(`${wallet.name} no longer signs messages for the connected account`);

  const answers: unknown = await Reflect.apply(sign, feature, [
    { account: standardAccount, message },
  ]);

  return readWalletSignature(wallet.name, answers, message);
}
