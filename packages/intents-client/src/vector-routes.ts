// The Vector wallet routes of the service, for an Ed25519 owner or an ML-DSA-44 owner.

import { post } from "#/service";
import type {
  Created,
  Discovered,
  Prepared,
  PreparedCancel,
  Relayed,
  Scheme,
  Submitted,
} from "#/service-types";

/** The signature scheme of an owner. A request that leaves it out names an Ed25519 owner. */
export type OwnerScheme = Scheme;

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

export interface DiscoverVectorWalletsRequest {
  owner: string;
  scheme?: OwnerScheme;
  through: number;
  wallets?: string[];
}

export interface PrepareVectorIntentRequest {
  wallet: string;
  plan: unknown;
  relay?: boolean;
  lookupTables?: string[];
  /** A relayed ML-DSA-44 text only: the page's Ed25519 payer, which writes and funds the signature buffer. */
  signatureWriter?: string;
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
 * The signature is base64: 64 bytes for Ed25519, 2,420 bytes for ML-DSA-44. `envelope` is the base64
 * header of the off-chain message that an Ed25519 owner's wallet signed around the text, as
 * `vectorEnvelope` builds it. Without it, the owner signed the raw text.
 */
export interface SubmitVectorIntentRequest {
  preview: string;
  signature: string;
  envelope?: string;
}

/// A followed scope that does not exist, or that the registry does not own, makes the route refuse.
export const createVectorWallet = (service: string, request: CreateVectorWalletRequest) =>
  post<Created>(service, "/v1/vector-wallets/create", request);

export const discoverVectorWallets = (service: string, request: DiscoverVectorWalletsRequest) =>
  post<Discovered>(service, "/v1/vector-wallets/discover", request);

export const prepareVectorIntent = (service: string, request: PrepareVectorIntentRequest) =>
  post<Prepared>(service, "/v1/vector-wallets/prepare", request);

export const submitVectorIntent = (service: string, request: SubmitVectorIntentRequest) =>
  post<Submitted>(service, "/v1/vector-wallets/submit", request);

export const cancelVectorTexts = (service: string, request: CancelVectorTextsRequest) =>
  post<PreparedCancel>(service, "/v1/vector-wallets/cancel", request);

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
  post<Relayed>(service, "/v1/vector-wallets/relay", request);
