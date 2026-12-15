export interface Range {
  start: number;
  end: number;
}

/// Where one intent's segment is in the transaction.
export interface VerifiedIntent {
  verify: number;
  /// The instructions that the record built.
  built: Range;
  /// `begin_intent` and every instruction after it that the segment holds.
  segment: Range;
  /// The statement that a shielded intent requires, read from the registry. `null` for another
  /// recipe. Only the wallet that built the spend can check the notes against it.
  spend: ShieldedStatement | null;
}

/// What a shielded spend does (`DESIGN.md`, 4.17). Addresses are base58, amounts are decimal
/// strings, and note data is hexadecimal.
export interface ShieldedStatement {
  protocol: string;
  circuit: { publisher: string; name: string; version: string; provingKeys: string };
  spender: string;
  notes: { owner: string; asset: string; amount: string; data: string }[];
  deposits: { account: string; asset: string; amount: string }[];
  withdrawals: { account: string; asset: string; amount: string }[];
}

export interface VerifiedTransaction {
  /// The plan message that the transaction proves. A signer compares it with the message it signs.
  message: string;
  intents: VerifiedIntent[];
  /// The positions of the instructions that no segment holds, other than ComputeBudget ones.
  unverified: number[];
}

/// An account with its data decoded. `null` stands for an account that does not exist.
export interface Account {
  owner: string;
  lamports: bigint;
  data: Uint8Array;
}

export type VerifyStep = { fetch: string[] } | { verified: VerifiedTransaction };

/// The bytes that a private bunker's owner signs: the derivation message, and a spend's text padded
/// to its circuit's size, both in base64.
export interface OwnerMessages {
  derivation: string;
  spend?: string;
}

/// One intent of a landed plan: its interface and implementation documents at the versions that the
/// intent names, the intent, the plan's outputs, all in base64, and the positions of its
/// instructions.
export interface LandedIntentInput {
  interface: string;
  implementation: string;
  intent: string;
  outputs: string;
  span: { start: number; end: number };
}

/// Each landed output in base units, and the reason for each output with none (`DESIGN.md`, 4.1).
export interface LandedIntentOutputs {
  outputs: Record<string, string | boolean>;
  absent: Record<string, string>;
}

export interface ReviewedFlowStep {
  start: number;
  count: number;
  recovery: boolean;
  key: string;
}

export interface ReviewedSigning {
  signers: string[];
  verified: VerifiedTransaction | null;
  known: string[];
  book: string | null;
  flow: ReviewedFlowStep | null;
}

export type SigningReviewStep = { fetch: string[] } | { reviewed: ReviewedSigning };

/// Values that the service chose and the review did not take from the request. The text shows each.
export interface VectorServiceChoices {
  /// The validity window in Unix seconds. The review requires it inside the wallet's lifetime.
  issuedAt: number;
  expiresAt: number;
  /// The relay fee in lamports, or `null` without a relay.
  relayLamports: string | null;
}

export interface ReviewedVectorText {
  text: string;
  display: string;
  guarantees: string[];
  systemWallet: string;
  feePayer: string;
  /// The reviewed form of the prepared transaction. A generated key signs only a submitted
  /// transaction with this commitment.
  commitment: string;
  serviceChosen: VectorServiceChoices;
}

export type VectorTextReviewStep = { fetch: string[] } | { reviewed: ReviewedVectorText };

/// The owner's approval of a reviewed Vector text: the review's commitment and the owner's
/// Ed25519 signature of the text, in base58.
export interface VectorApproval {
  /// The network and the Vector account that the page reviewed the text for.
  cluster: string;
  wallet: string;
  commitment: string;
  /// The owner's signature of the text, in base58.
  signature: string;
}

/// A submitted Vector transaction as the module reads it.
export interface VectorRelay {
  feePayer: string;
  coSigners: string[];
  signature: string;
  signatureBuffer: string | null;
  commitment: string;
}

export type VectorRelayStep = { fetch: string[] } | { relay: VectorRelay };

/// How the owner's wallet signed a Vector text: the raw text, or the text in a Solana off-chain
/// message. Keys and the application domain are base58.
export type SignedForm =
  | { kind: "text" }
  | { kind: "offchainV0"; applicationDomain: string; format: 0 | 1 | 2; signers: string[] }
  | { kind: "offchainV1"; signers: string[] };

/// The form of the bytes that the owner's wallet signed. `hardwareReadable` is `false` for a text
/// that a hardware wallet shows only as its hash.
export interface SignedVectorText {
  signedForm: SignedForm;
  hardwareReadable: boolean;
}
