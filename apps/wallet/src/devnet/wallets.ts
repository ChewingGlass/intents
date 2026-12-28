// The person's wallets through @solana/kit-plugin-wallet. It finds each Wallet Standard wallet,
// remembers the one the person connected, and reconnects it without a prompt on the next load.

import { readWalletSignature, type WalletSignature } from "@intents/client/owner-signature";
import {
  createClient,
  getTransactionDecoder,
  getTransactionEncoder,
  isTransactionModifyingSigner,
} from "@solana/kit";
import { type WalletState, walletWithoutSigner } from "@solana/kit-plugin-wallet";
import { getWallets } from "@wallet-standard/app";
import type { WalletAccount } from "@wallet-standard/base";
import type { UiWallet } from "@wallet-standard/ui";

import { utf8 } from "@/devnet/bytes";
import { OWNER_ED25519, type OwnerKind, type OwnerSigner, ownerKind } from "@/devnet/owner";
import { SIGN_OWNER_TEXT } from "@/devnet/owner-text-wallet";

const SIGN_MESSAGE = "solana:signMessage";

const WALLET_STORAGE_KEY = "intents:wallet";

export const walletClient = createClient().use(
  walletWithoutSigner({ chain: "solana:devnet", storageKey: WALLET_STORAGE_KEY })
);

/// Whether the plugin remembers a wallet that it reconnects on load. Storage that throws, as in a
/// private window, remembers none.
export function remembersWallet(): boolean {
  try {
    return localStorage.getItem(WALLET_STORAGE_KEY) !== null;
  } catch {
    return false;
  }
}

export type Connection = NonNullable<WalletState["connected"]>;

/// The parts of a connection that the owner reads.
export type OwnerConnection = Pick<Connection, "signer"> & {
  account: Pick<Connection["account"], "address" | "publicKey">;
  wallet: Pick<Connection["wallet"], "name" | "features">;
};

type TextSigner = Pick<OwnerSigner, "kind" | "sign">;

/// Connects `wallet` through the plugin, which remembers it for the next load.
export async function connectWallet(wallet: UiWallet): Promise<OwnerSigner> {
  await walletClient.wallet.connect(wallet);

  const connected = walletClient.wallet.getState().connected;
  if (connected === null) throw new Error(`${wallet.name} did not share an account.`);

  return ownerOf(connected);
}

/// The connected wallet as the owner. A wallet with `solana:signMessage` signs as an Ed25519 owner.
/// A wallet with `intents:signOwnerText` signs as the kind that its feature names.
export function ownerOf(connection: OwnerConnection): OwnerSigner {
  const { account, wallet } = connection;

  return {
    wallet: { name: wallet.name },
    ...textSigner(connection),
    identity: Uint8Array.from(account.publicKey),
    address: account.address,
    signOwnTransaction: ownTransactionSigner(connection),
  };
}

function textSigner(connection: OwnerConnection): TextSigner {
  const { features, name } = connection.wallet;

  if (features.includes(SIGN_MESSAGE)) return ed25519Signer(connection);
  if (features.includes(SIGN_OWNER_TEXT)) return ownerTextSigner(connection);

  throw new Error(`${name} cannot sign Bunker messages.`);
}

/// Signs through `solana:signMessage`. The plugin's `signMessage` keeps only the signature, so the
/// owner calls the Wallet Standard wallet itself and keeps the `signedMessage` beside it.
function ed25519Signer(connection: OwnerConnection): TextSigner {
  return {
    kind: OWNER_ED25519,
    sign: async (text) => {
      const message = utf8(text);
      const { feature, account } = standardFeature(connection, SIGN_MESSAGE);
      const answers = await call(connection, feature, "signMessage", { account, message });

      return readWalletSignature(connection.wallet.name, answers, message);
    },
  };
}

/// Signs through `intents:signOwnerText`, in the raw-text form only: the off-chain message header
/// names a 32-byte Ed25519 signer.
function ownerTextSigner(connection: OwnerConnection): TextSigner {
  const { name } = connection.wallet;
  const kind = ownerKind(Reflect.get(standardFeature(connection, SIGN_OWNER_TEXT).feature, "kind"));
  if (kind === null) throw new Error(`${name} names no owner kind that the page knows`);

  return {
    kind,
    sign: async (text) => {
      const message = utf8(text);
      const { feature, account } = standardFeature(connection, SIGN_OWNER_TEXT);
      const answers = await call(connection, feature, "signOwnerText", { account, message });

      return readOwnerTextSignature(name, answers, message, kind);
    },
  };
}

/// The first output of an `intents:signOwnerText` call for `message`, which must be of `kind` and
/// sign `message` as given.
export function readOwnerTextSignature(
  wallet: string,
  answers: unknown,
  message: Uint8Array,
  kind: OwnerKind
): WalletSignature {
  const output: unknown = Array.isArray(answers) ? Object(answers[0]) : null;
  const read = (field: string): unknown =>
    output === null ? null : Reflect.get(Object(output), field);
  const signature = read("signature");
  const signedMessage = read("signedMessage");

  if (!(signature instanceof Uint8Array)) throw new Error(`${wallet} returned no signature`);
  if (read("kind") !== kind)
    throw new Error(`${wallet} signed with another kind of key than the owner's`);
  if (!(signedMessage instanceof Uint8Array) || !sameBytes(signedMessage, message))
    throw new Error(
      `${wallet} signed something other than the message, so Bunker did not send it.`
    );

  return { signature, signedMessage };
}

function sameBytes(left: Uint8Array, right: Uint8Array): boolean {
  return left.length === right.length && left.every((byte, index) => byte === right[index]);
}

/// The feature `name` of the registered wallet behind `connection`, and the wallet's own account
/// object, as Wallet Standard asks.
function standardFeature(
  connection: OwnerConnection,
  name: `${string}:${string}`
): { feature: object; account: WalletAccount } {
  const { account, wallet } = connection;
  const standard = getWallets()
    .get()
    .find((registered) => registered.name === wallet.name);
  const standardAccount = standard?.accounts.find((entry) => entry.address === account.address);
  const feature = standard?.features[name];
  if (standardAccount === undefined || typeof feature !== "object" || feature === null)
    throw new Error(`${wallet.name} no longer signs messages for the connected account`);

  return { feature, account: standardAccount };
}

async function call(
  connection: OwnerConnection,
  feature: object,
  method: string,
  input: { account: WalletAccount; message: Uint8Array }
): Promise<unknown> {
  const sign = Reflect.get(feature, method);
  if (typeof sign !== "function")
    throw new Error(`${connection.wallet.name} no longer signs messages for the connected account`);

  return Reflect.apply(sign, feature, [input]);
}

function ownTransactionSigner(connection: OwnerConnection): OwnerSigner["signOwnTransaction"] {
  const { signer, wallet } = connection;
  if (signer === null || !isTransactionModifyingSigner(signer)) return null;

  return async (wire) => {
    const [signed] = await signer.modifyAndSignTransactions([getTransactionDecoder().decode(wire)]);
    if (signed === undefined) throw new Error(`${wallet.name} returned no transaction`);

    return Uint8Array.from(getTransactionEncoder().encode(signed));
  };
}
