// The intents service's routes and types, as `tooling/service/src/lib.rs` lists them. Every
// document comes from the service, which reads it from the registry.

import { z } from "zod";

import type {
  LabelEntry as GeneratedLabelEntry,
  LabelList,
  OrganizationSummary,
  RentCap,
} from "#/service-types";

/// One entry of a labels list, as the service generates its type.
export type LabelEntry = GeneratedLabelEntry;

export type Recipe =
  | "static"
  | "program"
  | "remote"
  | "remote transaction"
  | "shielded"
  | "read"
  | "remote outputs";

/// An interface input as the form reads it. `amountMint` is the reference to the mint whose
/// decimals an amount uses, such as `{inputs.mint}` or `{outputs.shareMint}`. An amount of an
/// output mint takes a decimal only when the implementation binds the output to an account.
export interface Input {
  name: string;
  type: string;
  signer: boolean;
  optional: boolean;
  amountMint: string | null;
  /// The kind of the entries that the interface's suggestions offer for the input, such as `mint`.
  labelKind: string | null;
}

/// What the form needs of an interface, from its definition. A read interface reads chain state
/// and builds no instructions (`DESIGN.md`, 4.20).
export interface InterfaceDocument {
  read: boolean;
  display: string;
  inputs: Input[];
  outputs: { name: string; type: string }[];
  /// Each postcondition's check, such as `outflow`, with its arguments. The spec words each
  /// guarantee, so a document holds no sentence (`DESIGN.md`, 4.1).
  postConditions: string[];
  /// The organization list that suggests input values, such as `solana.org/assets`.
  suggestions: string | null;
}

/// What places an amount's decimal point: a mint's decimals, or a `u8` input that holds them, for a
/// mint that the intent creates. `mint` can be an address, such as SOL's, in place of
/// a reference.
export type AmountDisplay = { mint: string } | { decimals: string };

/// An interface as `definitions` writes it. The service decompiles it from the registry.
/// A value that an interface binds: a reference to one of its inputs, such as `{inputs.amount}`, or a
/// literal in the input's JSON form.
export type BoundValue = string | number | boolean | string[];

/// A read interface that the client runs before it plans (`DESIGN.md`, 4.21). A read input that
/// `inputs` leaves out is an option of the action, which takes the read interface's own `default`.
export interface InterfaceRead {
  name: string;
  /// A read interface and a caret range, such as `solana.org/token.swap.quote@^1`.
  interface: string;
  inputs: Record<string, BoundValue>;
}

export interface InterfaceInput {
  name: string;
  type: string | { array: string };
  signer?: boolean;
  optional?: boolean;
  display?: { amount?: AmountDisplay };
  labelKind?: string;
  /// A read's output, such as `{reads.quote.outputs.minOut}`. The client fills the input from it and
  /// never asks the person.
  from?: string;
  /// The client fills the input with this value and offers it as an option the person can change.
  default?: BoundValue;
  /// The client makes a fresh key for this signer.
  new?: true;
  /// The order in which a client ranks routes by the value that each route's quote
  /// gives this input. An interface ranks one input at most.
  rank?: "higher" | "lower";
}

/// An input that the implementation declares itself, such as an Orca swap's `pool`.
/// It is optional, and the implementation's message prints it. A client fills it `from` a read
/// that the implementation binds, and a person can state another value. An intent names it in
/// `inputs` beside the interface's inputs.
export interface ImplementationInput {
  name: string;
  type: string | { array: string };
  optional: true;
  labelKind?: string;
  from?: string;
}

/// A read binding that also binds inputs of the read implementation.
export interface ReadBinding {
  implementation: string;
  inputs: Record<string, BoundValue>;
}

/// The read implementation and range that a binding names, in either form.
export function boundImplementation(binding: string | ReadBinding): string {
  return typeof binding === "string" ? binding : binding.implementation;
}

/// A postcondition: one check, such as `{ "outflow": { "from", "mint", "max" } }`.
export type PostCondition = Record<string, unknown>;

/// An output, and the kind of label that a client keeps for its address, such as
/// `multisig`. An `intent` output can name in `from` the read output that gives its stored
/// `execute`, which the service fills.
export interface InterfaceOutput {
  name: string;
  type: string | { array: string };
  display?: { amount?: AmountDisplay };
  labelKind?: string;
  from?: string;
  rentPayer?: string;
}

export interface InterfaceDefinition {
  id: string;
  version: string;
  read?: true;
  suggestions?: string;
  reads?: InterfaceRead[];
  inputs: InterfaceInput[];
  outputs: InterfaceOutput[];
  display: string;
  /// Words that find the interface besides its verb, such as `earn` for `vault.deposit`.
  keywords?: string[];
  postConditions: PostCondition[];
  /// The accounting values that a landed transaction reports, such as the shares
  /// that a deposit minted.
  measuredOutputs?: InterfaceOutput[];
}

/// A check of `applies`, as the service decompiles it. `message` is what a client shows when it
/// fails. An amount bound is in base units. An extension is a Token-2022 extension by its camelCase
/// name, such as `transferFeeConfig`.
export type AppliesCheck = { message?: string } & (
  | { value: string; present: boolean }
  | { value: string; equals: string }
  | { value: string; notEquals: string }
  | { value: string; atLeast: string }
  | { account: string; owner: string; discriminator?: string }
  | { account: string; owner: string; extension: string }
  | { account: string; owner: string; withoutExtension: string }
);

/// An implementation as `definitions` writes it, with the fields that the playground reads.
export interface ImplementationDefinition {
  id: string;
  version: string;
  cluster: string;
  /// The interface and the caret range of its versions, such as `solana.org/token.swap@^1.3`.
  implements: string;
  /// The checks that must all hold for the implementation to apply to an intent's inputs.
  applies?: AppliesCheck[];
  recipe: {
    kind: "static" | "program" | "remote" | "shielded" | "read";
    returns?: "instructions" | "transaction" | "outputs";
  };
  /// The read implementation that serves each read of the interface, by the read's name, such as
  /// `{ quote: "solana.org/token2022.create.quote@^1" }` (`DESIGN.md`, 4.21). A
  /// binding can be an object that binds inputs.
  reads?: Record<string, string | ReadBinding>;
  /// The implementation's own inputs.
  inputs?: ImplementationInput[];
  /// What the signer reads. A request's message says who settles it, by when, and how to cancel it.
  message: string;
  /// What the implementation promises beyond the interface's guarantees.
  postConditions?: PostCondition[];
  /// The kinds of accounts whose authority keys rule 3 keeps.
  accountKinds?: AccountKind[];
  /// The region and compliance restrictions that the publisher states. A hint: nothing onchain reads
  /// it, and the owner does not sign it.
  restrictions: Restrictions;
}

/// An ISO 3166-1 alpha-2 code in upper case, such as `US`.
export type CountryCode = string;

/// `true` or `false` when the publisher knows the answer, and `null` when it is unknown.
export type RestrictionAnswer = boolean | null;

/// What a publisher states about who may take part, in the vocabulary of the Earn API of the
/// Solana Developer Platform. Each list is sorted and holds each code once.
export interface StatedRestrictions {
  /// Where a participant may not be located, resident or organized.
  prohibited: CountryCode[];
  /// Where only qualified, professional or accredited investors may take part.
  qualifiedOnly: CountryCode[];
  requiresKyc: RestrictionAnswer;
  requiresKyb: RestrictionAnswer;
  geographicallyRestricted: RestrictionAnswer;
  /// The protocol refuses users that are not eligible, so the lists are not the gate.
  protocolScreens: RestrictionAnswer;
  termsUrl?: string;
  /// The day that the publisher last read the terms, such as `2026-11-30`.
  reviewedAt?: string;
}

/// `"notStated"` means that the publisher states nothing. It never means "no restrictions".
export type Restrictions = "notStated" | StatedRestrictions;

/// The restrictions of the newest published version, when it is not the version that the service
/// evaluated. A client applies the stricter of the two (`stricterRestrictions`).
export interface NewestRestrictions {
  version: string;
  restrictions: Restrictions;
}

/// The accounts of `owner` whose data starts with `discriminator`, and is `dataLength` bytes long
/// when it is set. `name` is what a guarantee calls the kind.
export interface AccountKind {
  name: string;
  owner: string;
  discriminator?: string;
  dataLength?: string;
  authorities: { offset: string; tag?: string }[];
}

export interface VersionEntry {
  version: string;
  publishSlot: string;
  approved: boolean;
  removed: boolean;
  tier: number;
}

/// A publisher's notice that a document has a replacement, an end of life, or both.
export interface Deprecation {
  replacedBy: string | null;
  /// A UTC time.
  endOfLife: string | null;
}

/// "Deprecated. Use chewing.glass/x. Supported until 2027-06-30."
export function deprecationText(deprecation: Deprecation): string {
  const replacement = deprecation.replacedBy === null ? "" : ` Use ${deprecation.replacedBy}.`;
  const endOfLife =
    deprecation.endOfLife === null ? "" : ` Supported until ${deprecation.endOfLife.slice(0, 10)}.`;

  return `Deprecated.${replacement}${endOfLife}`;
}

/// An index as the service lists it. `shown` is the version that the playground shows: the head,
/// or the newest version that is not removed.
export interface ListedIndex {
  id: string;
  organization: string;
  name: string;
  address: string;
  head: string | null;
  updateAuthority: string;
  versions: VersionEntry[];
  shown: string | null;
  deprecation: Deprecation | null;
  /// The registry's definition pause authority paused the document, so no intent of it runs.
  paused: boolean;
}

export interface ListedInterface extends ListedIndex {
  approveNewVersions: boolean;
  approveAuthority: string;
}

export interface ListedImplementation extends ListedIndex {
  /// The id of the interface that it implements.
  interface: string | null;
  approved: boolean;
  /// The first part of its name, which its program file calls `programName`, such as `kamino`.
  programName: string;
  /// The restrictions that its shown version states, or `null` when the answer did not read that
  /// version.
  restrictions: Restrictions | null;
}

/// The registry's admin, and whether only the admin creates organizations. With the authorities
/// of each organization and index, a page can leave out the administration actions that an address
/// cannot sign.
export interface RegistryConfig {
  admin: string;
  organizationsGated: boolean;
  /// The key that pauses any definition, or `null` before the admin names one. Only the pause
  /// admin unpauses.
  definitionPauseAuthority: string | null;
  definitionPauseAdmin: string | null;
}

/// The rules that each new wallet scope starts with, and its maximum message age in seconds.
export interface ScopeDefaults {
  rules: string[];
  maximumAge: number;
}

export interface Registry {
  /// `null` before the registry holds its config.
  config: RegistryConfig | null;
  /// `null` before the registry admin writes the scope defaults.
  scopeDefaults: ScopeDefaults | null;
  organizations: { name: string; address: string; authority: string }[];
  interfaces: ListedInterface[];
  implementations: ListedImplementation[];
  circuits: ListedIndex[];
}

/// What a shielded recipe proves with: its proving keys and prover module by SHA-256, and where to
/// fetch them (`DESIGN.md`, 4.17).
export interface CircuitDefinition {
  id: string;
  version: string;
  protocol: string;
  proofSystem: string;
  provingKeys: string;
  module?: string;
  sources: string[];
}

/// One published version, with its document decompiled from the registry's bytes.
export interface Published<Definition> extends VersionEntry {
  id: string;
  address: string;
  document: Definition;
  bytes: string;
  /// An implementation's builder program, `null` for a recipe without one. A reader parses it with
  /// `BuilderProgramSchema` of `builder-program.ts`.
  builder?: unknown;
  /// The builder pin of an implementation's index for this version, or `null`.
  builderPin?: unknown;
}

/// Whether an implementation applies to the inputs: its `applies` checks hold, one fails, or the inputs do
/// not compile.
export type CandidateStatus = "applies" | "doesNotApply" | "invalidInputs" | "unknown";

export interface Candidate {
  id: string;
  version: string;
  recipe: Recipe;
  approved: boolean;
  deprecation: Deprecation | null;
  status: CandidateStatus;
  reason: string | null;
  /// Whether this one does not apply and passed the most `applies` checks, among those with the same
  /// approval. Its message is the one to show when none applies.
  closest?: boolean;
  /// For `doesNotApply`, the input that the failed `applies` check reads, and the implementation's
  /// message for it, such as `the stake program delegates at least 1 SOL`.
  failed?: { input: string | null; message: string | null } | null;
  /// The inputs with each amount in base units, as this implementation reads them, when it applies.
  inputs: Record<string, unknown> | null;
  restrictions: Restrictions;
  newestRestrictions: NewestRestrictions | null;
}

export interface PlannedInstruction {
  programAddress: string;
  accounts: { address: string; role: number }[];
  data: string;
}

/// A stored `execute` of an intent output, which the service read through the read that the
/// interface names for the output (`DESIGN.md`, 4.21). `data` is its instruction data in hex, and a
/// request states it in `storedExecutes`. `intent` is what it runs, with its amounts in base units.
export interface FoundStoredExecute {
  data: string;
  intent: {
    interface: string;
    implementation: string;
    inputs: Record<string, unknown>;
    display: string | null;
  };
}

/// An input that `execute` fills with a measured output of an earlier intent (`DESIGN.md`, 4.1).
/// `from` counts intents from zero. The output is what the earlier intent adds to a holding, or a
/// field of an account that it writes. `spends` is set when a postcondition limits an outflow or a
/// delegation by the input. The signed text states the reference and never `estimate`, which is the
/// output's value in the plan's simulation, in the base units of `mint`. A field without an amount
/// display has no mint.
export interface ChainedInput {
  input: string;
  from: OutputReference;
  measurement: "increase" | "field";
  spends: boolean;
  estimate: { amount: string; mint: string | null };
}

/// An output of an earlier intent of the same plan, as an input's `from` names it.
export interface OutputReference {
  intent: number;
  output: string;
}

/// The mint of what a measured output adds. The mint of SOL is the System address.
export interface MeasuredMint {
  output: string;
  mint: string;
}

/// `instructions` and `computeBudget` are absent for a provider's signed transaction. `transaction`
/// is absent when the request asks for the instructions alone.
export interface Plan {
  message: string;
  intents: {
    /// The whole intent, base64. A private intent goes onchain with its private inputs blanked, so
    /// the verifier and the wallet read its message from this.
    intent: string;
    /// The version accounts of the intent's interface and implementation, base58. The intent does
    /// not name its documents, and `/v1/landed` reads them here.
    versions: { interface: string; implementation: string };
    display: string;
    /// The sentence of each postcondition, which the spec words from its check.
    guarantees: string[];
    /// Each output that the interface gives a label kind, such as a new multisig.
    keptOutputs?: KeptOutput[];
    /// Absent from a service before chained amounts.
    chained?: ChainedInput[];
    /// Absent from a service before measured mints.
    measuredMints?: MeasuredMint[];
    builder: { program: string } | null;
    verify: number | null;
    span: { start: number; end: number };
    builderSimulations: number;
    /// Present when the request did not state the stored `execute`s and the service read them.
    foundStoredExecutes?: FoundStoredExecute[];
  }[];
  request: unknown;
  signers: { address: string; role: string }[];
  priorityFeeLamports: string;
  instructions?: PlannedInstruction[];
  /// `largerHeap` is true when the transaction requests more heap than the default frame of 32 KiB.
  /// The planner requests a larger frame only when a simulation ran out of heap in the default one.
  /// It is absent from a service before the heap frame was measured.
  computeBudget?: {
    unitLimit: string;
    loadedAccountsDataSizeLimit: string;
    heapSize: string;
    largerHeap?: boolean;
  };
  transaction?: {
    version: "legacy" | 0 | 1;
    messageBytes: string;
    lastValidBlockHeight: string | null;
    presigned: { address: string; signature: string }[];
  };
  /// `unitsByInstruction` is `null` for a builtin program, which logs no units.
  simulation: { unitsConsumed: string; unitsByInstruction: (string | null)[] };
  rpcCalls: Record<string, number>;
}

/// Every whole intent that a plan holds, base64, which a verifier and a wallet render from.
export function knownIntents(plan: Pick<Plan, "intents">): string[] {
  return plan.intents.map((planned) => planned.intent);
}

/// One step of a `sign`: a plan, named, with what its signer signs.
export interface SignStep extends Omit<Plan, "request" | "rpcCalls"> {
  name: string;
  signs: "transaction" | "digest" | "message";
}

/// An output that an interface gives a label kind, with its value, so a client can keep the
/// account, such as a multisig in a wallet's saved list.
export interface KeptOutput {
  name: string;
  kind: string;
  value: string;
}

/// What the caller does next (`DESIGN.md`, 4.1).
export type Next =
  /// `then` is `done` when the request is done once these transactions land.
  | {
      kind: "sign";
      land: "inOrder" | "bundle";
      steps: SignStep[];
      then: "done" | "continue";
    }
  | { kind: "build"; step: string; spend: Record<string, unknown> }
  | {
      kind: "wait";
      step: string;
      until: Record<string, unknown>;
      message: string;
      checkAfter: string;
    }
  | {
      kind: "done";
      message: string;
    };

/// Every call of the loop answers the same shape. The caller keeps `progress` and sends it back
/// unchanged.
export interface Answer {
  transactions: { step: string; signature: string }[];
  progress: Record<string, unknown>;
  /// The one step of the request, for a wizard.
  steps: { name: string; state: "done" | "current" | "pending" }[];
  /// The first answer warns of each deprecated document that the request pins.
  warnings?: string[];
  next: Next;
  /// What each landed step's transaction reported, by the step's name.
  landed?: Record<string, LandedStep>;
  pendingUntil: { blockHeight: string } | null;
  rpcCalls: Record<string, number>;
}

/// A step's landed transaction (`DESIGN.md`, 4.1). The outputs come from the transaction's token
/// balances, so they prove nothing onchain.
export type LandedStep =
  | { status: "landed"; slot: string; intents: MeasuredOutputs[] }
  | { status: "unreadable"; message: string }
  | { status: "notFoundYet" };

/// One intent's measured outputs. An amount is a `ReadAmount`. `absent` says why an output has no value.
export interface MeasuredOutputs {
  outputs: Record<string, unknown>;
  absent: Record<string, string>;
}

/// The body of `POST /v1/read`: a read interface, its implementation, and the inputs.
export interface ReadBody {
  interface: string;
  implementation: string;
  inputs: Record<string, unknown>;
  allowUnapproved?: boolean;
}

/// An output with an `amount` display, as Solana RPC gives a token amount.
export interface ReadAmount {
  /// The base units.
  amount: string;
  decimals: number;
  /// The amount with its decimals, such as `1.5`.
  uiAmountString: string;
  mint: string;
}

/// What a read returned. `outputs` holds each output in base units, and an amount also with its
/// mint's decimals. `message` and `display` render them. The outputs prove nothing onchain.
export interface ReadAnswer {
  interface: string;
  implementation: string;
  recipe: Recipe;
  outputs: Record<string, unknown>;
  /// For each `bytes[]` output, the intent of each stored `execute` that it holds. A value of another
  /// form gives `null`. A service of an earlier version leaves the field out.
  storedIntents?: Record<string, unknown[]>;
  /// The outputs in borsh, as hex.
  rawOutputs: string;
  message: string;
  display: string;
  rpcCalls: Record<string, number>;
}

/// One read of `POST /v1/reads`. Without `implementation`, the service reads with the one approved
/// implementation whose `applies` checks hold for the inputs.
export interface BatchedRead {
  interface: string;
  implementation?: string;
  inputs: Record<string, unknown>;
  allowUnapproved?: boolean;
}

/// One read's answer in a batch, or its error, such as `noImplementation` when no approved
/// implementation applies.
export type BatchedAnswer =
  | Omit<ReadAnswer, "rpcCalls">
  | { error: { code: string; message: string; details?: unknown } };

/// What `POST /v1/reads` returned: each read's answer, in the order of the request.
export interface ReadsAnswer {
  reads: BatchedAnswer[];
  rpcCalls: Record<string, number>;
}

/// The body of `POST /v1/intents/continue`.
export interface ContinueBody {
  progress: Record<string, unknown>;
  signatures?: string[];
  /// The spend that the caller's wallet built for the last `build`.
  built?: Record<string, unknown>;
}

/// A refusal. `code` is an `ErrorCode` of the service, or `unreadableAnswer` for an answer that is not
/// the route's JSON.
export class ServiceError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
    readonly details: unknown
  ) {
    super(message);
  }
}

const RefusalSchema = z.object({
  error: z.object({ code: z.string(), message: z.string(), details: z.unknown() }),
});

/// A call to the service at `base`, such as `/api` behind a dev server or the service's own URL. The
/// answer must parse with `schema`, and any other status is a refusal.
export async function call<T>(
  base: string,
  path: string,
  schema: z.ZodType<T>,
  init?: RequestInit
): Promise<T> {
  const response = await fetch(`${base}${path}`, init);
  const text = await response.text();
  const body = jsonOf(text);
  const unreadable = (reason: string) =>
    new ServiceError(response.status, "unreadableAnswer", `${path}: ${reason}`, text.slice(0, 200));

  if (!response.ok) {
    const refusal = RefusalSchema.safeParse(body);
    if (!refusal.success) throw unreadable(`the service answered ${response.status}`);

    const { code, message, details } = refusal.data.error;
    throw new ServiceError(response.status, code, message, details);
  }

  const answer = schema.safeParse(body);
  if (!answer.success) throw unreadable(z.prettifyError(answer.error));

  return answer.data;
}

function jsonOf(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}

export function post<T>(
  base: string,
  path: string,
  body: unknown,
  schema: z.ZodType<T>,
  headers: Record<string, string> = {}
): Promise<T> {
  return call(base, path, schema, {
    method: "POST",
    headers: { "content-type": "application/json", ...headers },
    body: JSON.stringify(body),
  });
}

const LabelListSchema = z.object({
  address: z.string(),
  entries: z.array(z.object({ address: z.string(), label: z.string(), kind: z.string() })),
}) satisfies z.ZodType<LabelList>;

const RentCapSchema = z.object({ rentCap: z.string() }) satisfies z.ZodType<RentCap>;

/// An answer whose type this package writes by hand, until the service generates it. Only its JSON
/// object form is checked here, and each reader checks the fields that it uses.
const handTyped = <T>() =>
  z.custom<T>((value) => typeof value === "object" && value !== null && !Array.isArray(value));

function shown(index: Omit<ListedIndex, "shown">): string | null {
  return index.head ?? index.versions.filter((entry) => !entry.removed).at(-1)?.version ?? null;
}

/// `solana.org/token.transfer` as the path `solana.org/token.transfer`, with each part encoded.
function idPath(id: string): string {
  return id.split("/").map(encodeURIComponent).join("/");
}

type ServiceTransport = {
  get<T>(path: string, schema: z.ZodType<T>): Promise<T>;
  send<T>(
    path: string,
    body: unknown,
    schema: z.ZodType<T>,
    headers?: Record<string, string>
  ): Promise<T>;
};

/// One intent of a landed transaction, as the wallet's history shows it. `message` is the text that
/// the owner signed, rendered from the chain as it is now. `signed` tells whether the owner's
/// signature covers that text, for a bunker's intent. A label that changed since makes it `false`.
/// An intent that does not render holds `error`, and one that does not decode `decodeError`.
export interface HistoryIntent {
  interface?: string;
  implementation?: string;
  inputs?: Record<string, unknown>;
  message?: string;
  display?: string;
  signed?: boolean | null;
  error?: string;
  decodeError?: string;
}

interface HistoryTransaction {
  signature: string;
  slot: string;
  blockTime: number | null;
  status: "succeeded" | "failed";
  /// Why the transaction failed, in short.
  error?: string;
  /// The change of the wallet's lamports, as a decimal integer.
  lamportsChange: string | null;
  /// Why the service cannot read the transaction, which then shows as `other`.
  readError?: string;
}

/// A transaction with no registry call is `other`, such as a plain transfer in.
export type HistoryEntry =
  | (HistoryTransaction & { kind: "intents"; intents: HistoryIntent[] })
  | (HistoryTransaction & { kind: "other" });

/// A page of a wallet's history, newest first. `next` is the `before` of the following page.
export interface WalletHistory {
  transactions: HistoryEntry[];
  next: string | null;
}

function registryRoutes({ get, send }: ServiceTransport) {
  return {
    registry: () =>
      get("/v1/registry", handTyped<Registry>()).then((registry) => ({
        ...registry,
        interfaces: registry.interfaces.map((listed) => ({ ...listed, shown: shown(listed) })),
        implementations: registry.implementations.map((listed) => ({
          ...listed,
          shown: shown(listed),
        })),
      })),
    /// What one organization publishes, whether new bunkers allow it, and its profile.
    organization: (name: string) =>
      get(`/v1/organizations/${encodeURIComponent(name)}`, handTyped<OrganizationSummary>()),
    circuitVersion: (id: string, version: string) =>
      get(
        `/v1/circuits/${idPath(id)}/versions/${version}`,
        handTyped<Published<CircuitDefinition>>()
      ),
    interfaceVersion: (id: string, version: string) =>
      get(
        `/v1/interfaces/${idPath(id)}/versions/${version}`,
        handTyped<Published<InterfaceDefinition>>()
      ),
    implementationVersion: (id: string, version: string) =>
      get(
        `/v1/implementations/${idPath(id)}/versions/${version}`,
        handTyped<Published<ImplementationDefinition>>()
      ),
    matches: (interfaceId: string, version: string, body: unknown) =>
      send(
        `/v1/interfaces/${idPath(interfaceId)}/versions/${version}/matches`,
        body,
        z.object({ implementations: z.array(handTyped<Candidate>()) })
      ).then((answer) => answer.implementations),
  };
}

function intentRoutes({ send }: ServiceTransport) {
  return {
    start: (request: unknown, tamper = false) =>
      send("/v1/intents", request, handTyped<Answer>(), tamper ? { "x-intents-tamper": "1" } : {}),
    resume: (body: ContinueBody) => send("/v1/intents/continue", body, handTyped<Answer>()),
    read: (body: ReadBody) => send("/v1/read", body, handTyped<ReadAnswer>()),
    reads: (reads: BatchedRead[]) => send("/v1/reads", { reads }, handTyped<ReadsAnswer>()),
    /// The lamports that `transaction` spends on rent when the vault of `multisig` runs it.
    proposalRent: (multisig: string, transaction: unknown) =>
      send("/v1/proposals/rent", { multisig, transaction }, RentCapSchema).then(
        (answer) => answer.rentCap
      ),
  };
}

function labelRoutes({ get }: ServiceTransport) {
  return {
    /// An organization's list by its id, such as `solana.org/assets`.
    labelList: (id: string) => get(`/v1/labels/${idPath(id)}`, LabelListSchema),
    book: (owner: string) => get(`/v1/labels/book/${owner}`, LabelListSchema),
    /// `lists` are organization lists, such as `solana.org/assets`, whose labels the displays
    /// print. No signed text prints them.
    walletHistory: (
      wallet: string,
      before: string | null,
      limit: number,
      lists: readonly string[] = []
    ) =>
      get(
        `/v1/wallets/${wallet}/history?limit=${limit}${before === null ? "" : `&before=${before}`}${
          lists.length === 0 ? "" : `&lists=${lists.map(encodeURIComponent).join(",")}`
        }`,
        handTyped<WalletHistory>()
      ),
  };
}

/// The service's routes at `base`.
export function serviceClient(base: string) {
  const transport: ServiceTransport = {
    get: (path, schema) => call(base, path, schema),
    send: (path, body, schema, headers) => post(base, path, body, schema, headers),
  };

  return {
    ...registryRoutes(transport),
    ...intentRoutes(transport),
    ...labelRoutes(transport),
  };
}

/// The mint that an amount display names, or `null` when it names none.
export function amountMintOf(display: AmountDisplay | undefined): string | null {
  return display !== undefined && "mint" in display ? display.mint : null;
}

/// The form's view of an interface definition.
export function interfaceForm(definition: InterfaceDefinition): InterfaceDocument {
  return {
    read: definition.read === true,
    display: definition.display,
    inputs: definition.inputs.map((input) => ({
      name: input.name,
      type: typeName(input.type),
      signer: input.signer ?? false,
      optional: input.optional ?? false,
      amountMint: amountMintOf(input.display?.amount),
      labelKind: input.labelKind ?? null,
    })),
    outputs: definition.outputs.map((output) => ({
      name: output.name,
      type: typeName(output.type),
    })),
    postConditions: definition.postConditions.map(checkText),
    suggestions: definition.suggestions ?? null,
  };
}

/// A check and its arguments, such as `outflow from {inputs.from}, mint {inputs.mint}, max
/// {inputs.amount}`.
export function checkText(condition: PostCondition): string {
  const [kind, body] = Object.entries(condition)[0] ?? ["check", {}];
  const args =
    body !== null && typeof body === "object" && !Array.isArray(body)
      ? Object.entries(body).map(([name, value]) => `${name} ${String(value)}`)
      : Array.isArray(body)
        ? body.map(String)
        : [];

  return args.length === 0 ? kind : `${kind} ${args.join(", ")}`;
}

/// `address[]` for an array of addresses.
function typeName(type: string | { array: string }): string {
  return typeof type === "string" ? type : `${type.array}[]`;
}

const REMOTE_RECIPES: Record<NonNullable<ImplementationDefinition["recipe"]["returns"]>, Recipe> = {
  instructions: "remote",
  transaction: "remote transaction",
  outputs: "remote outputs",
};

export function recipeOf(definition: ImplementationDefinition): Recipe {
  return definition.recipe.kind === "remote"
    ? REMOTE_RECIPES[definition.recipe.returns ?? "instructions"]
    : definition.recipe.kind;
}

export function isReadAmount(value: unknown): value is ReadAmount {
  return (
    typeof value === "object" && value !== null && "uiAmountString" in value && "amount" in value
  );
}
