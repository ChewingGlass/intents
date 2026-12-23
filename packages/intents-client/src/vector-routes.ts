// The Vector wallet routes of the service, for an Ed25519 owner or an ML-DSA-44 owner.

import { type ChainedInput, type KeptOutput, type LandedMint, post } from "#/service";

/** The signature scheme of an owner. A request that leaves it out names an Ed25519 owner. */
export type OwnerScheme = "ed25519" | "mlDsa44";

/** An Ed25519 owner is a base58 public key. An ML-DSA-44 owner is a base64 public key of 1,312 bytes. */
export interface CreateVectorWalletRequest {
  owner: string;
  scheme?: OwnerScheme;
  payer: string;
  /// A shared scope that the wallet's first text follows. The first message creates the own scope,
  /// and registers the wallet with each guard of this scope.
  follows?: string | null;
  index: number;
  /// Lamports, as a decimal string or a number, that the create sends from the payer to the system
  /// wallet. The wallet then pays the rent of its first signed text, such as `bunker.open`.
  fundLamports?: string | number;
}

interface CreatedVectorWallet {
  wallet: string;
  systemWallet: string;
  index: number;
  lastValidBlockHeight: number;
  /// The wallet's own scope.
  scope: string;
}

/** An Ed25519 create is one message. */
export interface CreatedEd25519Wallet extends CreatedVectorWallet {
  messageBytes: string;
}

/**
 * An ML-DSA-44 create is several base64 messages that the payer signs and sends in order, each
 * after the one before lands. The first holds the key and is a v1 message.
 */
export interface CreatedMlDsa44Wallet extends CreatedVectorWallet {
  messages: string[];
}

export interface DiscoverVectorWalletsRequest {
  owner: string;
  scheme?: OwnerScheme;
  through: number;
  wallets?: string[];
}

export interface VectorWalletCard {
  address: string;
  systemWallet: string;
  scope: string;
  index: number;
  migrated: boolean;
}

export interface PrepareVectorIntentRequest {
  wallet: string;
  plan: unknown;
  relay?: boolean;
  lookupTables?: string[];
  /** A relayed ML-DSA-44 text only: the page's Ed25519 payer, which writes and funds the signature buffer. */
  signatureWriter?: string;
}

export interface PreparedVectorIntent {
  /** The same fields as the intent of an ordinary plan. */
  display: string;
  guarantees: string[];
  keptOutputs: KeptOutput[];
  /** One list for each intent, in the plan's order. A service before chained amounts sends none. */
  chained?: ChainedInput[][];
  /** One list for each intent, in the plan's order. A service before landed mints sends none. */
  landedMints?: LandedMint[][];
  preview: string;
  text: string;
  /** The unsigned v1 transaction in base64, with a zero blockhash, that the wallet reviews. */
  message: string;
  scheme: OwnerScheme;
  /** The owner's public key in the encoding of its scheme. */
  signer: string;
  wallet: string;
  systemWallet: string;
}

/**
 * A cancel moves one nonce and runs nothing. Without `lane` it moves the main nonce, which stops
 * every unsent text. With `lane`, a nonce account of the wallet, it stops only that lane's texts.
 * Without `relay`, the payer signs and pays the transaction that `submitVectorIntent` returns. With
 * `relay`, the vault pays the relay's fee and Kora sends the cancel, so the request names no payer.
 * The service refuses a relay unless the wallet has an editable own scope with no guard and the
 * verifier runs. The refusal says to send an unpaid cancel.
 */
export interface CancelVectorTextsRequest {
  wallet: string;
  lane?: string | null;
  payer?: string;
  relay?: boolean;
}

/**
 * The text is `cancel every unsent text`, with ` in lane <lane>` for a lane, then a `Relay: <amount>
 * SOL to <payer>` line for a relayed cancel, then the network and nonce lines.
 */
export interface PreparedVectorCancel {
  preview: string;
  text: string;
  /** The unsigned v1 transaction in base64. */
  message: string;
  scheme: OwnerScheme;
  signer: string;
  wallet: string;
  systemWallet: string;
  lane: string | null;
}

/**
 * The signature is base64: 64 bytes for Ed25519, 2,420 bytes for ML-DSA-44. `envelope` is the base64
 * header of the off-chain message that an Ed25519 owner's wallet signed around the text, as
 * `vectorEnvelope` builds it. Without it, the owner signed the raw text.
 */
export interface SubmitVectorIntentRequest {
  preview: string;
  signature: string;
  envelope?: string;
}

/**
 * A relayed text with no new key answers `signature` of the landed transaction. Any other text
 * answers `messageBytes`, which the fee payer signs and sends.
 */
export interface SubmittedVectorIntent {
  signature?: string;
  messageBytes?: string;
  lastValidBlockHeight?: number;
  /** The keys of new accounts that sign beside the fee payer, after the page approves the message. */
  coSigners?: string[];
  /** ML-DSA-44 only, when the signature does not fit inline: the messages that fill the buffer. They land before `messageBytes`. */
  signatureBufferMessages?: string[];
  /** ML-DSA-44 only, with a buffer: the message that closes it for its rent. It lands after `messageBytes`. */
  closeMessageBytes?: string;
  /** A relayed text with a buffer: the base58 writer of the buffer. The relay request names it again. */
  signatureWriter?: string;
}

/// A followed scope that does not exist, or that the registry does not own, makes the route refuse.
export const createVectorWallet = (service: string, request: CreateVectorWalletRequest) =>
  post<CreatedEd25519Wallet | CreatedMlDsa44Wallet>(service, "/v1/vector-wallets/create", request);

export const discoverVectorWallets = (service: string, request: DiscoverVectorWalletsRequest) =>
  post<{ wallets: VectorWalletCard[] }>(service, "/v1/vector-wallets/discover", request);

export const prepareVectorIntent = (service: string, request: PrepareVectorIntentRequest) =>
  post<PreparedVectorIntent>(service, "/v1/vector-wallets/prepare", request);

export const submitVectorIntent = (service: string, request: SubmitVectorIntentRequest) =>
  post<SubmittedVectorIntent>(service, "/v1/vector-wallets/submit", request);

export const cancelVectorTexts = (service: string, request: CancelVectorTextsRequest) =>
  post<PreparedVectorCancel>(service, "/v1/vector-wallets/cancel", request);

/** A base58 Ed25519 signature of a relayed message by a key beside Kora. */
export interface CoSignature {
  address: string;
  signature: string;
}

/** A relayed submit whose new accounts' keys signed `messageBytes`. Kora signs first and sends it. */
export interface RelayVectorIntentRequest {
  messageBytes: string;
  signatures: CoSignature[];
  /** The base58 writer of the signature buffer that an ML-DSA-44 `Verify` reads. */
  signatureWriter?: string;
}

export const relayVectorIntent = (service: string, request: RelayVectorIntentRequest) =>
  post<{ signature: string }>(service, "/v1/vector-wallets/relay", request);
