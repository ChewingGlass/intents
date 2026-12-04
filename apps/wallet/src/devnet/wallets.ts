// The person's wallets through @solana/kit-plugin-wallet. It finds each Wallet Standard wallet,
// remembers the one the person connected, and reconnects it without a prompt on the next load.

import {
  createClient,
  getTransactionDecoder,
  getTransactionEncoder,
  isTransactionModifyingSigner,
} from "@solana/kit";
import { type WalletState, walletWithoutSigner } from "@solana/kit-plugin-wallet";

import type { Owner } from "@/devnet/owner";

export const walletClient = createClient().use(
  walletWithoutSigner({ chain: "solana:devnet", storageKey: "bunker:wallet" })
);

export type Connection = NonNullable<WalletState["connected"]>;

/// The connected wallet as the owner. Its texts go through the wallet's `solana:signMessage`.
export function ownerOf(connection: Connection): Owner {
  const { account, signer, wallet } = connection;

  return {
    wallet: { name: wallet.name },
    account: { address: account.address, publicKey: Uint8Array.from(account.publicKey) },
    signMessage: async (message) => Uint8Array.from(await walletClient.wallet.signMessage(message)),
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
