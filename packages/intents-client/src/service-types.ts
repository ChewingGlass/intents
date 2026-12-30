// Generated from the service's Rust types by `INTENTS_WRITE_TYPES=1 cargo test -p intents-service typescript`.
// Do not edit.

export type ErrorCode = "ambiguousImplementation" | "badDocument" | "builderTooNew" | "busy" | "cancelUnpaid" | "confirmedRead" | "destinationCannotSpend" | "doesNotApply" | "doesNotFit" | "ensureFailed" | "invalidIntent" | "invalidRequest" | "kora" | "labels" | "landed" | "mintsNotInPool" | "missingSigner" | "needsBuild" | "needsStoredExecute" | "newAccount" | "noDocument" | "noImplementation" | "noPayers" | "noPrice" | "noProver" | "noRoute" | "noVersion" | "notAMint" | "notAWhirlpool" | "notApproved" | "outOfScope" | "paused" | "plan" | "previewExpired" | "privateNotSupported" | "proverBusy" | "proverRefused" | "proverUnavailable" | "read" | "registryLoading" | "relay" | "relayUnavailable" | "remote" | "removed" | "rentCap" | "rpc" | "rpcAccounting" | "rpcBudget" | "runFirst" | "signatureMismatch" | "signatureNeeded" | "strandsBunker" | "timeout" | "transaction" | "unknownCircuit" | "unknownImplementation" | "unknownInterface" | "unknownOrganization" | "unproven" | "unresolved" | "vectorWallet" | "verify" | "versionPin" | "versionTooNew" | "wrongAccount" | "wrongDocument";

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
 * The implementation of each intent, such as `solana.org/system.token.transfer@1.0.0`, as
 * the text names it.
 */
implementations: Array<string>, 
/**
 * The builder program of each intent that has one, once for each implementation.
 */
builders: Array<StepBuilder>, display: string, 
/**
 * The guarantees of each intent, in the order of the intents.
 */
guarantees: Array<Array<string>>, keptOutputs: { name: string; kind: string; value: string }[], chained: { input: string; from: { intent: number; output: string }; measurement: "increase" | "field"; spends: boolean; estimate: { amount: string; mint: string | null } }[][], measuredMints: { output: string; mint: string }[][], };

export type HeldBackVersion = { 
/**
 * The document's id, such as `solana.org/token.transfer`.
 */
document: string, 
/**
 * The version that the plan uses, or `None` when no version is old enough.
 */
used: string | null, newer: string, secondsLeft: number, minimumSeconds: number, };

export type StepBuilder = { implementation: string, builder: BuilderProgram, };

export type BuilderProgram = { program: string, 
/**
 * `None` when the program has no program data of the upgradeable loader, or it did not load.
 */
deployment: Deployment | null, verifiedBuild: VerifiedBuild, };

export type Deployment = { programData: string, deploySlot: number, upgrade: Upgrade, 
/**
 * The lowercase hex SHA-256 of the executable, as `solana-verify get-program-hash` prints it.
 */
executableHash: string, };

export type Upgrade = { "kind": "upgradeable", authority: string, } | { "kind": "immutable" };

export type VerifiedBuild = { "status": "verified", repository: string, commit: string | null, verifiedHash: string, } | { "status": "unverified" } | { "status": "notChecked", reason: string, };

export type SubmittedMessageBytes = { messageBytes: string, lastValidBlockHeight: number, 
/**
 * The keys of new accounts that sign beside the fee payer, after the page approves the message.
 */
coSigners: Array<string>, 
/**
 * Messages that only the fee payer signs, which land in order before `messageBytes`, such as
 * the epoch update of a stake pool.
 */
setupMessages: Array<string>, };

export type Submitted = { "kind": "landed", signature: string, } | { "kind": "sign", messageBytes: string, lastValidBlockHeight: number, 
/**
 * The keys of new accounts that sign beside the fee payer, after the page approves the message.
 */
coSigners: Array<string>, 
/**
 * Messages that only the fee payer signs, which land in order before `messageBytes`, such as
 * the epoch update of a stake pool.
 */
setupMessages: Array<string>, } | { "kind": "buffered", signatureBufferMessages: Array<string>, closeMessageBytes: string, 
/**
 * The writer of the buffer of a relayed text, which the relay request names again.
 */
signatureWriter?: string, messageBytes: string, lastValidBlockHeight: number, 
/**
 * The keys of new accounts that sign beside the fee payer, after the page approves the message.
 */
coSigners: Array<string>, 
/**
 * Messages that only the fee payer signs, which land in order before `messageBytes`, such as
 * the epoch update of a stake pool.
 */
setupMessages: Array<string>, };

export type ScopeSetupMessages = { wallet: string, systemWallet: string, scope: string, index: number, messages: Array<string>, };

export type PreparedCancel = { preview: string, text: string, message: string, scheme: Scheme, signer: string, wallet: string, systemWallet: string, lane: string | null, };

export type Relayed = { signature: string, };

export type LabelList = { address: string, entries: Array<LabelEntry>, };

export type LabelEntry = { address: string, label: string, kind: string, };

export type RentCap = { rentCap: string, };

export type OrganizationSummary = { name: string, address: string | null, authority: string | null, 
/**
 * The documents that are not deprecated.
 */
counts: DocumentCounts, deprecatedCounts: DocumentCounts, 
/**
 * The id of each interface that is not deprecated.
 */
interfaces: Array<string>, programs: Array<ProgramSummary>, restrictions: RestrictionTallies, 
/**
 * The registry's scope defaults hold `org:<name>`, so each new bunker allows it.
 */
inDefaults: boolean, profile: Profile | null, };

export type DocumentCounts = { interfaces: number, implementations: number, circuits: number, };

export type ProgramSummary = { programName: string, implementations: number, 
/**
 * The interfaces that they implement, each once.
 */
interfaces: Array<string>, };

export type RestrictionTallies = { notStated: number, stated: number, unread: number, geographicallyRestricted: number, requiresKyc: number, requiresKyb: number, };

export type Profile = { source: ProfileSource, 
/**
 * The profile's `authority` is the organization's authority onchain.
 */
confirmed: boolean, name: string, description: string | null, url: string | null, authority: string | null, 
/**
 * The display name of each program, by the `programName` of its program file.
 */
programs: { [key in string]: string }, };

export type ProfileSource = "organization" | "service";
