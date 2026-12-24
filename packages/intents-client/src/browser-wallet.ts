// A browser wallet through the Wallet Standard. The page finds each wallet that
// registers, connects one account, and asks it to sign. The wallet sees the transaction bytes, not
// the intent's message, so the page shows the message and the chain checks it.

import { concat, equal } from "#/bytes";
import { readWalletSignature, type WalletSignature } from "#/owner-signature";
import { createStore } from "#/store";
import { type Presigned, presignedFor, transactionLayout } from "#/transaction-layout";

const CHAIN = "solana:mainnet";
/// The chain of a transaction that the page sends to devnet itself, so the wallet reads it there.
export const DEVNET_CHAIN = "solana:devnet";

interface StandardAccount {
  address: string;
  publicKey: Uint8Array;
}

export interface StandardWallet {
  name: string;
  icon: string;
  accounts: readonly StandardAccount[];
  features: Readonly<Record<string, unknown>>;
}

interface Registration {
  register: (...wallets: StandardWallet[]) => () => void;
}

type Listener = (wallets: StandardWallet[]) => void;

const registered = new Set<StandardWallet>();
const listeners = new Set<Listener>();

const registration: Registration = {
  register: (...wallets) => {
    for (const wallet of wallets) registered.add(wallet);
    for (const listener of listeners) listener([...registered]);

    return () => {
      for (const wallet of wallets) registered.delete(wallet);
    };
  },
};

/// A wallet that loads after the page registers through this event, and one that loaded before it
/// answers the `app-ready` event.
export function watchWallets(listener: Listener): () => void {
  listeners.add(listener);
  listener([...registered]);

  return () => listeners.delete(listener);
}

window.addEventListener("wallet-standard:register-wallet", (event) => {
  const callback = event instanceof CustomEvent ? event.detail : null;

  if (typeof callback === "function") callback(registration);
});
window.dispatchEvent(new CustomEvent("wallet-standard:app-ready", { detail: registration }));

/// A wallet's feature as a method, or `null` when the wallet does not have it.
function method(wallet: StandardWallet, feature: string, name: string) {
  const value = wallet.features[feature];
  const found = typeof value === "object" && value !== null ? Reflect.get(value, name) : null;

  return typeof found === "function"
    ? (input: unknown) => Reflect.apply(found, value, [input])
    : null;
}

function required(wallet: StandardWallet, feature: string, name: string) {
  const call = method(wallet, feature, name);

  if (call === null) throw new Error(`${wallet.name} does not support ${feature}`);

  return call;
}

export interface Connected {
  wallet: StandardWallet;
  account: StandardAccount;
}

export async function connect(wallet: StandardWallet): Promise<Connected> {
  const answer = await required(wallet, "standard:connect", "connect")({});
  const accounts: unknown = Reflect.get(Object(answer), "accounts");
  const account = Array.isArray(accounts)
    ? accounts.find(isAccount)
    : wallet.accounts.find(isAccount);

  if (account === undefined) throw new Error(`${wallet.name} connected no account`);

  return { wallet, account };
}

function isAccount(value: unknown): value is StandardAccount {
  return (
    typeof value === "object" &&
    value !== null &&
    typeof Reflect.get(value, "address") === "string" &&
    Reflect.get(value, "publicKey") instanceof Uint8Array
  );
}

export async function signMessage(
  connected: Connected,
  message: Uint8Array
): Promise<WalletSignature> {
  const answers = await required(
    connected.wallet,
    "solana:signMessage",
    "signMessage"
  )({
    account: connected.account,
    message,
  });

  return readWalletSignature(connected.wallet.name, answers, message);
}

/// Whether the connected wallet signs transactions, not only messages.
export function signsTransactions(connected: Connected): boolean {
  return "solana:signTransaction" in connected.wallet.features;
}

/// The wallet's signature over the transaction of `message`. The wallet sees the transaction with
/// the signatures of `presigned` in place, and a wallet that changes the message gets refused.
export async function signTransaction(
  connected: Connected,
  message: Uint8Array,
  presigned: Presigned,
  chain = CHAIN
): Promise<Uint8Array> {
  const layout = transactionLayout(message);
  const position = layout.signers.findIndex((signer) => equal(signer, connected.account.publicKey));

  if (position < 0) throw new Error("the connected account does not sign this transaction");

  const answers = await required(
    connected.wallet,
    "solana:signTransaction",
    "signTransaction"
  )({
    account: connected.account,
    transaction: layout.wire(layout.signers.map((signer) => presignedFor(signer, presigned))),
    chain,
  });
  const signed: unknown = Array.isArray(answers)
    ? Reflect.get(Object(answers[0]), "signedTransaction")
    : null;

  if (!(signed instanceof Uint8Array))
    throw new Error(`${connected.wallet.name} returned no transaction`);

  if (!equal(layout.messageOf(signed), message)) {
    throw new Error(
      `${connected.wallet.name} changed the transaction, so the page does not send it`
    );
  }

  return layout.signatureOf(signed, position);
}

/// The signed transaction that the wallet returns for `message`, which only the wallet signs. A
/// wallet may add its own instructions, such as compute budget or guards, so the page sends what
/// the wallet signed. Use it only for a transaction that moves the wallet's own funds, which the
/// wallet shows the person, never for an intent's transaction.
export async function signOwnTransaction(
  connected: Connected,
  message: Uint8Array,
  chain: string
): Promise<Uint8Array> {
  const layout = transactionLayout(message);

  if (
    layout.signers.length !== 1 ||
    !equal(layout.signers[0] ?? new Uint8Array(), connected.account.publicKey)
  )
    throw new Error("the connected account is not the only signer of this transaction");

  const answers = await required(
    connected.wallet,
    "solana:signTransaction",
    "signTransaction"
  )({ account: connected.account, transaction: layout.wire([new Uint8Array(64)]), chain });
  const signed: unknown = Array.isArray(answers)
    ? Reflect.get(Object(answers[0]), "signedTransaction")
    : null;

  if (!(signed instanceof Uint8Array))
    throw new Error(`${connected.wallet.name} returned no transaction`);

  return signed;
}

/// The transaction of `message` when `presigned` holds a signature for each of its signers, or
/// `null` when another signer must still sign.
export function signedTransaction(message: Uint8Array, presigned: Presigned): Uint8Array | null {
  const layout = transactionLayout(message);
  const signatures = layout.signers.map((signer) => presignedFor(signer, presigned));

  return signatures.some((signature) => signature.every((byte) => byte === 0))
    ? null
    : layout.wire(signatures);
}

/// `sha256("TSPP/derive/v1")`: the application domain of the Privacy Rings key derivation.
const DERIVATION_DOMAIN = Uint8Array.from([
  0x1d, 0x32, 0xa8, 0x85, 0x33, 0xaf, 0x12, 0xd3, 0x5e, 0x5a, 0xc6, 0xfc, 0xe8, 0x17, 0xa4, 0xcb,
  0x81, 0x0b, 0xcc, 0x41, 0x15, 0x38, 0x6b, 0x14, 0xa7, 0x8e, 0x8b, 0x2e, 0xf0, 0x9d, 0x86, 0x4c,
]);
const OFFCHAIN_MAGIC = new TextEncoder().encode("solana offchain");

/// allow-verbose: a wire format that the wallet signs byte for byte.
/// The offchain message v0 that a Privacy Rings wallet signs to derive its private keys: the
/// signing domain `0xff "solana offchain"`, version 0, the application domain, format 0, one
/// signer, the signer's key, the payload's length as a little-endian u16, and `TSPP/derive/v1`.
/// Helius's SDK accepts only a signature over these exact bytes.
export function derivationMessage(publicKey: Uint8Array): Uint8Array {
  const payload = new TextEncoder().encode("TSPP/derive/v1");

  return concat([
    Uint8Array.of(0xff),
    OFFCHAIN_MAGIC,
    Uint8Array.of(0),
    DERIVATION_DOMAIN,
    Uint8Array.of(0, 1),
    publicKey,
    Uint8Array.of(payload.length & 0xff, payload.length >> 8),
    payload,
  ]);
}

/// Whether `signature` is the account's Ed25519 signature over `message`.
export async function verifySignature(
  publicKey: Uint8Array,
  message: Uint8Array,
  signature: Uint8Array
): Promise<boolean> {
  const key = await crypto.subtle.importKey("raw", Uint8Array.from(publicKey), "Ed25519", false, [
    "verify",
  ]);

  return crypto.subtle.verify("Ed25519", key, Uint8Array.from(signature), Uint8Array.from(message));
}

/// The page's connected wallet, which every component reads through `useConnectedWallet`.
export const connectedWallet = createStore<Connected | null>(null);
