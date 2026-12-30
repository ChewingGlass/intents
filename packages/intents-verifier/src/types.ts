/// Where one intent's step is in the transaction.
export interface VerifiedIntent {
  /// The position of the `execute` that builds and runs the intent's instructions.
  verify: number;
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

/// A Vector account as the caller's RPC answers it. `owner` is the program that owns it.
export interface VectorAccountInput {
  cluster: string;
  address: string;
  owner: string;
  data: Uint8Array;
}

/// The identity that a Vector account stores. `key` is the base64 of the owner's whole key.
export interface VectorWalletIdentity {
  systemWallet: string;
  verifier: string;
  key: string;
  index: number;
}

/// An account with its data decoded. `null` stands for an account that does not exist.
export interface Account {
  owner: string;
  lamports: bigint;
  data: Uint8Array;
}

export type VerifyStep = { fetch: string[] } | { verified: VerifiedTransaction };

/// One intent of a landed plan: its interface and implementation documents at the versions that the
/// intent names, the intent, and the plan's outputs, all in base64.
export interface LandedIntentInput {
  interface: string;
  implementation: string;
  intent: string;
  outputs: string;
}

/// Each measured output in base units, and the reason for each output with none (`DESIGN.md`, 4.1).
export interface LandedIntentOutputs {
  outputs: Record<string, string>;
  absent: Record<string, string>;
}

export interface ReviewedSigning {
  signers: string[];
  verified: VerifiedTransaction | null;
  known: string[];
  book: string | null;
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
  /// The guarantees of each step, in the order of the steps.
  guarantees: string[][];
  systemWallet: string;
  feePayer: string;
  /// The reviewed form of the prepared transaction. A generated key signs only a submitted
  /// transaction with this commitment.
  commitment: string;
  serviceChosen: VectorServiceChoices;
  /// What the scope guard sees of each step, in the order of the steps. A direct op runs no guard
  /// hook, so its list is empty.
  guardSteps: GuardStep[];
}

/// The scope key of a step's interface in base58, which a timing rule of the guard's config names,
/// and the action that a schedule of the step states in base64: its version accounts, then its
/// intent. A step that reads an earlier step has no action, because no schedule can state it.
export interface GuardStep {
  interfaceKey: string;
  action: string | null;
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
