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

/// A bunker's account (`programs/bunker`) and one of its vaults. The bunker derives from the create
/// key that signed its `open`, and the vault from the bunker and its index. No address derives from
/// the owner, so the owner can change.
export interface BunkerAddresses {
  bunker: string;
  vaultIndex: number;
  vault: string;
}

/// What a page knows of a bunker: the create key that it generated for the open, which names the
/// default vault, or the bunker and a vault's index, which is 0 when it is left out.
export type BunkerSource = { createKey: string } | { bunker: string; vaultIndex?: number };

/// A bunker that an owner's key account lists and that still names the owner, at its default vault.
export interface OwnedBunker extends BunkerAddresses {
  createKey: string;
}

/// One step of an owner's list of bunkers with no IO: the accounts to fetch next, or the bunkers.
export type OwnedBunkersStep = { fetch: string[] } | { bunkers: OwnedBunker[] };

/// How the owner's wallet signed a text: the raw text, or the text in a Solana off-chain message.
/// A request carries it beside the signature, and the bunker rebuilds the message around its own
/// text. Keys and the application domain are base58.
export type SignedForm =
  | { kind: "text" }
  | { kind: "offchainV0"; applicationDomain: string; format: 0 | 1 | 2; signers: string[] }
  | { kind: "offchainV1"; signers: string[] };

/// The owner's signature of a text, checked over the bytes that the wallet signed.
/// `hardwareReadable` is `false` for a text that a hardware wallet shows only as its hash.
/// `ownerKind` is the kind that the chain records for the owner, which the module read.
export interface OwnerSignature {
  readonly signature: Uint8Array;
  readonly signedForm: SignedForm;
  readonly hardwareReadable: boolean;
  readonly ownerKind: number;
}

/// Why the module refused an owner's signature. `unknownOwnerKind` names a kind that no scheme in
/// the module checks.
export type OwnerSignatureRefusal = "unknownOwnerKind" | "wrongOwnerSignature";

/// The module reads the owner's kind from the bunker account that the caller names, or before `open`
/// from the owner's key account, and a stored key from that key account. The caller names neither.
export type OwnerSignatureCheck =
  | { readonly kind: "verified"; readonly ownerKind: number }
  | { readonly kind: OwnerSignatureRefusal; readonly message: string };

/// One step of an owner's signature check with no IO: the accounts to fetch next, or the check.
export type OwnerSignatureStep = { fetch: string[] } | { check: OwnerSignatureCheck };

/// The owner's signature of a bunker's text and the vault that runs it. A relayer's wallet signs a
/// co-signed relay only of that vault.
export interface BunkerText {
  owner: string;
  vault: string;
  signature: string;
}

/// The owner's approval of a relayed text. `commitment` is the reviewed execute's commitment, or
/// `null` for the owner's approval of a lone open, whose canonical form the module checks.
export interface BunkerApproval extends BunkerText {
  commitment: string | null;
}

interface RelayBase extends BunkerAddresses {
  feePayer: string;
  coSigners: string[];
}

/// A relayed execute, after an optional open of its bunker.
export interface RelayedExecute extends RelayBase {
  kind: "execute";
  /// The owner and the create key of an `open` before the execute, or `null` without one.
  openOwner: string | null;
  openCreateKey: string | null;
  /// `null` for an execute that reads the owner's signature from `signatureBuffer`.
  signature: string | null;
  signatureBuffer: string | null;
  commitment: string;
}

/// A lone open that its owner signed: the canonical open of the create key's bunker, whose only
/// co-signer is the create key. `signature` is the owner's signature of the open text.
export interface RelayedOpen extends RelayBase {
  kind: "open";
  openOwner: string;
  openCreateKey: string;
  signature: string;
}

export type BunkerRelay = RelayedExecute | RelayedOpen;

export interface ReviewedText {
  text: string;
  /// Empty for an open, which names no nonce.
  nonce: string;
  /// `false` for a text that a hardware wallet shows only as its hash.
  hardwareReadable: boolean;
}

export interface ReviewedExecution {
  readonly display: string;
  readonly guarantees: readonly string[];
  readonly keptOutputs: readonly Readonly<{ name: string; kind: string; value: string }>[];
  readonly commitment: string;
  readonly coSigners: readonly string[];
  readonly movements: readonly ReviewedMovement[];
}

export interface ReviewedMovement {
  readonly direction: "gives" | "gets";
  readonly condition: number;
  readonly mint: string;
  readonly mintReference: string;
  readonly amount: string;
  readonly decimals: number | null;
}

export type OwnerReviewStep =
  | { fetch: string[] }
  | { reviewed: ReviewedText; execution: ReviewedExecution | null };

export type BunkerRelayStep = { fetch: string[] } | { relay: BunkerRelay | null };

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
