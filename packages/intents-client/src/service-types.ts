// Generated from the service's Rust types by `INTENTS_WRITE_TYPES=1 cargo test -p intents-service typescript`.
// Do not edit.

export type ErrorCode = "ambiguousImplementation" | "badDocument" | "builderTooNew" | "busy" | "cancelUnpaid" | "confirmedRead" | "destinationCannotSpend" | "doesNotApply" | "doesNotFit" | "ensureFailed" | "invalidIntent" | "invalidRequest" | "kora" | "labels" | "landed" | "mintsNotInPool" | "missingSigner" | "needsBuild" | "needsStoredExecute" | "newAccount" | "noDocument" | "noImplementation" | "noPayers" | "noPrice" | "noProver" | "noRoute" | "noVersion" | "notAMint" | "notAWhirlpool" | "notApproved" | "outOfScope" | "paused" | "plan" | "previewExpired" | "privateNotSupported" | "proverBusy" | "proverRefused" | "proverUnavailable" | "read" | "registryLoading" | "relay" | "relayUnavailable" | "remote" | "removed" | "rentCap" | "rpc" | "rpcAccounting" | "rpcBudget" | "signatureMismatch" | "signatureNeeded" | "timeout" | "transaction" | "unknownCircuit" | "unknownImplementation" | "unknownInterface" | "unproven" | "unresolved" | "vectorWallet" | "verify" | "versionPin" | "versionTooNew" | "wrongAccount" | "wrongDocument";

export type Refusal = { error: RefusalBody, };

export type RefusalBody = { code: ErrorCode, message: string, details: unknown, };

export type Scheme = "ed25519" | "mlDsa44";

export type Created = { wallet: string, systemWallet: string, lastValidBlockHeight: number, index: number, 
/**
 * The wallet's own scope.
 */
scope: string, messages: Array<string>, };

export type WalletCard = { address: string, systemWallet: string, scope: string, index: number, migrated: boolean, };

export type Discovered = { wallets: Array<WalletCard>, };

export type Prepared = { preview: string, text: string, message: string, scheme: Scheme, 
/**
 * The owner's public key in the encoding of its scheme.
 */
signer: string, wallet: string, systemWallet: string, 
/**
 * What the transaction also runs without the owner's signature, such as the registration with
 * each guard of a followed scope.
 */
alsoRuns: Array<string>, 
/**
 * Each newer version that the scope's minimum version age holds back.
 */
heldBack: Array<HeldBackVersion>, 
/**
 * The implementation of each intent, such as `chewing.glass/intents.token.transfer@1.0.0`, as
 * the text names it.
 */
implementations: Array<string>, display: string, guarantees: Array<string>, keptOutputs: { name: string; kind: string; value: string }[], chained: { input: string; from: { intent: number; output: string }; estimate: { amount: string; mint: string } }[][], landedMints: { output: string; mint: string }[][], };

export type HeldBackVersion = { 
/**
 * The document's id, such as `chewing.glass/token.transfer`.
 */
document: string, 
/**
 * The version that the plan uses, or `None` when no version is old enough.
 */
used: string | null, newer: string, slotsLeft: number, minimumSlots: number, 
/**
 * `slots_left` at the cluster's measured slot time. Slot times change, so it is an estimate.
 */
estimatedSecondsLeft: number | null, 
/**
 * `minimum_slots` at the cluster's measured slot time.
 */
estimatedMinimumSeconds: number | null, };

export type SubmittedMessageBytes = { messageBytes: string, lastValidBlockHeight: number, 
/**
 * The keys of new accounts that sign beside the fee payer, after the page approves the message.
 */
coSigners: Array<string>, };

export type Submitted = { "kind": "landed", signature: string, } | { "kind": "sign", messageBytes: string, lastValidBlockHeight: number, 
/**
 * The keys of new accounts that sign beside the fee payer, after the page approves the message.
 */
coSigners: Array<string>, } | { "kind": "buffered", signatureBufferMessages: Array<string>, closeMessageBytes: string, 
/**
 * The writer of the buffer of a relayed text, which the relay request names again.
 */
signatureWriter?: string, messageBytes: string, lastValidBlockHeight: number, 
/**
 * The keys of new accounts that sign beside the fee payer, after the page approves the message.
 */
coSigners: Array<string>, };

export type ScopeSetupMessages = { wallet: string, systemWallet: string, scope: string, index: number, messages: Array<string>, };

export type PreparedCancel = { preview: string, text: string, message: string, scheme: Scheme, signer: string, wallet: string, systemWallet: string, lane: string | null, };

export type Relayed = { signature: string, };

export type LabelList = { address: string, entries: Array<LabelEntry>, };

export type LabelEntry = { address: string, label: string, kind: string, };

export type RentCap = { rentCap: string, };
