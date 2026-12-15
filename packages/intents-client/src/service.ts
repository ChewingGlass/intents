// The intents service's routes and types, as `crates/service/src/lib.rs` lists them. Every
// document comes from the service, which reads it from the registry.

export type Recipe =
  | "static"
  | "program"
  | "remote"
  | "remote transaction"
  | "shielded"
  | "flow"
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
  /// The organization list that suggests input values, such as `chewing.glass/assets`.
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
  /// A read interface and a caret range, such as `chewing.glass/token.swap.quote@^1`.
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
/// `multisig`. An `intent` output can name the read output that gives its witness,
/// which the service fills. A read's `intent` output names its rent payer.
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
  landedOutputs?: InterfaceOutput[];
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
  /// The interface and the caret range of its versions, such as `chewing.glass/token.swap@^1.3`.
  implements: string;
  /// The checks that must all hold for the implementation to apply to an intent's inputs.
  applies?: AppliesCheck[];
  recipe: {
    kind: "static" | "program" | "remote" | "shielded" | "flow" | "read";
    returns?: "instructions" | "transaction" | "outputs";
  };
  /// The read implementation that serves each read of the interface, by the read's name, such as
  /// `{ quote: "chewing.glass/token2022.create.quote@^1" }` (`DESIGN.md`, 4.21). A
  /// binding can be an object that binds inputs.
  reads?: Record<string, string | ReadBinding>;
  /// The implementation's own inputs.
  inputs?: ImplementationInput[];
  /// What the signer reads. A request's message says who settles it, by when, and how to cancel it.
  message: string;
  /// What the implementation promises beyond the interface's guarantees.
  postConditions?: PostCondition[];
  /// The accounts of other programs' instructions where a payer may stand, because
  /// the instruction creates an account with that payer's lamports (`DESIGN.md`, 4.5).
  funderSlots?: FunderSlot[];
  /// The kinds of accounts whose authority keys rule 3 keeps.
  accountKinds?: AccountKind[];
}

/// A payer may stand at `account` of an instruction of `program` whose data starts with
/// `dataPrefix`. `program` is an address or `{accounts.<name>}`.
export interface FunderSlot {
  program: string;
  /// Hex. Absent when every instruction of the program has the slot.
  dataPrefix?: string;
  account: string;
  /// The most lamports that the instruction puts above the rent-exempt minimums of the accounts
  /// that it creates, as a decimal string.
  prefund?: { maxLamports: string };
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
}

/// The registry's admin, and whether only the admin creates organizations. With the authorities
/// of each organization and index, a page can leave out the administration actions that an address
/// cannot sign.
export interface RegistryConfig {
  admin: string;
  organizationsGated: boolean;
  /// The key that pauses and unpauses any definition, or `null` before the admin names one.
  definitionPauseAuthority: string | null;
  definitionPauseAdmin: string | null;
}

export interface Registry {
  /// `null` before the registry holds its config.
  config: RegistryConfig | null;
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
  /// For `doesNotApply`, the input that the failed `applies` check reads, and the implementation's
  /// message for it, such as `the stake program delegates at least 1 SOL`.
  failed?: { input: string | null; message: string | null } | null;
  /// The inputs with each amount in base units, as this implementation reads them, when it applies.
  inputs: Record<string, unknown> | null;
}

export interface PlannedInstruction {
  programAddress: string;
  accounts: { address: string; role: number }[];
  data: string;
}

/// The witness of an intent output, which the service read through the read that the interface
/// names for the output (`DESIGN.md`, 4.21). Its amounts are in base units.
export interface FoundWitness {
  interface: string;
  implementation: string;
  inputs: Record<string, unknown>;
  options: Record<string, boolean>;
  rentPayer: string;
}

/// `instructions` and `computeBudget` are absent for a provider's signed transaction. `transaction`
/// is absent when the request asks for the instructions alone.
export interface Plan {
  message: string;
  intents: {
    /// The whole intent, base64. A private intent goes onchain with its private inputs blanked, so
    /// the verifier and the wallet read its message from this.
    intent: string;
    display: string;
    /// The sentence of each postcondition, which the spec words from its check.
    guarantees: string[];
    /// Each output that the interface gives a label kind, such as a new multisig.
    keptOutputs?: KeptOutput[];
    builder: { program: string } | null;
    verify: number | null;
    span: { start: number; end: number };
    builderSimulations: number;
    /// The witnesses that the request did not hold, which the service read from the stored
    /// transaction's first check.
    foundWitnesses?: FoundWitness[];
  }[];
  /// The flow's whole intent, base64, when the plan is a step of a flow. `begin_intent` holds it
  /// with the inputs that the step does not show blanked.
  flowIntent: string | null;
  request: unknown;
  signers: { address: string; role: string }[];
  priorityFeeLamports: string;
  instructions?: PlannedInstruction[];
  computeBudget?: Record<string, string>;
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
export function knownIntents(plan: Pick<Plan, "intents" | "flowIntent">): string[] {
  const intents = plan.intents.map((planned) => planned.intent);

  return plan.flowIntent === null ? intents : [...intents, plan.flowIntent];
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
      /// The flow's outcome, such as `fulfilled`, or `null` when the request names no outcome.
      outcome: string | null;
      /// The outcome's landed outputs, by name. An amount is a `ReadAmount`.
      outputs: Record<string, unknown>;
      /// The transaction that emitted the outcome's event, and its slot.
      signature?: string;
      slot?: string;
    };

/// Every call of the loop answers the same shape. The caller keeps `progress` and sends it back
/// unchanged.
export interface Answer {
  transactions: { step: string; signature: string }[];
  progress: Record<string, unknown>;
  /// Each step of the request, for a wizard. A request that is not a flow has one step.
  steps: { name: string; state: "done" | "current" | "pending" | "stopped" }[];
  /// The first answer warns of each deprecated document that the request pins.
  warnings?: string[];
  next: Next;
  /// What each landed step's transaction reported, by the step's name.
  landed?: Record<string, LandedStep>;
  pendingUntil: { blockHeight: string } | null;
  rpcCalls: Record<string, number>;
}

/// A step's landed transaction (`DESIGN.md`, 4.1). The outputs come from the transaction's events or
/// token balances, so they prove nothing onchain.
export type LandedStep =
  | { status: "landed"; slot: string; intents: LandedOutputs[] }
  | { status: "unreadable"; message: string }
  | { status: "notFoundYet" };

/// One intent's landed outputs. An amount is a `ReadAmount`. `absent` says why an output has no value.
export interface LandedOutputs {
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
  /// Stops the flow. The service then plans the recovery of the last step that landed.
  stop?: boolean;
}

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

interface ErrorBody {
  error?: { code: string; message: string; details: unknown };
}

/// One entry of a labels list: the label that names an address, and the kind of the address.
export interface LabelEntry {
  address: string;
  label: string;
  kind: string;
}

/// A labels list: an organization's list, or a user's book. A list that does not exist yet has no
/// entries.
export interface LabelList {
  address: string;
  entries: LabelEntry[];
}

/// `coSigners` are the keys beside the fee payer that the message needs, such as a shield's
/// depositor. Each signs the message, and the fee payer's wallet takes the signatures as
/// `presigned`.
export interface BunkerTransaction {
  transaction: NonNullable<Plan["transaction"]>;
  instructions: number;
  coSigners: string[];
}

/// A bunker owner's private side (`/v1/bunker/private`): the derivation message that the owner's
/// wallet signs once, and the shared PDA that owns every bunker owner's notes.
export interface PrivateBunker {
  owner: string;
  /// Base64.
  derivationMessage: string;
  sharedOwner: string;
  users: string;
}

export interface PrivateNotes {
  registered: boolean;
  leaf: string;
  notes: { mint: string; amount: string }[];
}

/// A private call before its proof: the proof goes at `proofOffset` of the instruction's data.
export interface PrivateCall {
  instruction: unknown;
  proofOffset: number;
}

/// What the page proves in its worker: a circuit, and its inputs as xark's JSON.
export interface PrivateProving {
  circuit: string;
  inputs: Record<string, unknown>;
  call: PrivateCall;
}

export interface PrivateRegistration extends PrivateProving {
  leaf: string;
}

/// A spend before the owner signs: the text that the wallet shows, and `message`, the padded
/// bytes that it signs, in base64.
export interface PrivatePrepared extends PrivateProving {
  text: string;
  message: string;
}

/// A shield deposits from `depositor`, which co-signs it and must not be the fee payer: a relayer's
/// key pays only the fee.
export type PrivateAction =
  | { kind: "shield"; mint: string; amount: string; depositor: string }
  | { kind: "transfer"; mint: string; amount: string; recipient: string };

/// A call to the service at `base`, such as `/api` behind a dev server or the service's own URL.
export async function call<T>(base: string, path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(`${base}${path}`, init);
  const body = (await response.json()) as T & ErrorBody;

  if (body.error !== undefined) {
    throw new ServiceError(
      response.status,
      body.error.code,
      body.error.message,
      body.error.details
    );
  }

  return body;
}

export function post<T>(
  base: string,
  path: string,
  body: unknown,
  headers: Record<string, string> = {}
): Promise<T> {
  return call<T>(base, path, {
    method: "POST",
    headers: { "content-type": "application/json", ...headers },
    body: JSON.stringify(body),
  });
}

function shown(index: Omit<ListedIndex, "shown">): string | null {
  return index.head ?? index.versions.filter((entry) => !entry.removed).at(-1)?.version ?? null;
}

/// `chewing.glass/token.transfer` as the path `chewing.glass/token.transfer`, with each part encoded.
function idPath(id: string): string {
  return id.split("/").map(encodeURIComponent).join("/");
}

type ServiceTransport = {
  get<T>(path: string): Promise<T>;
  send<T>(path: string, body: unknown, headers?: Record<string, string>): Promise<T>;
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
      get<Registry>("/v1/registry").then((registry) => ({
        ...registry,
        interfaces: registry.interfaces.map((listed) => ({ ...listed, shown: shown(listed) })),
        implementations: registry.implementations.map((listed) => ({
          ...listed,
          shown: shown(listed),
        })),
      })),
    circuitVersion: (id: string, version: string) =>
      get<Published<CircuitDefinition>>(`/v1/circuits/${idPath(id)}/versions/${version}`),
    interfaceVersion: (id: string, version: string) =>
      get<Published<InterfaceDefinition>>(`/v1/interfaces/${idPath(id)}/versions/${version}`),
    implementationVersion: (id: string, version: string) =>
      get<Published<ImplementationDefinition>>(
        `/v1/implementations/${idPath(id)}/versions/${version}`
      ),
    matches: (interfaceId: string, version: string, body: unknown) =>
      send<{ implementations: Candidate[] }>(
        `/v1/interfaces/${idPath(interfaceId)}/versions/${version}/matches`,
        body
      ).then((answer) => answer.implementations),
  };
}

function intentRoutes({ send }: ServiceTransport) {
  return {
    start: (request: unknown, tamper = false) =>
      send<Answer>("/v1/intents", request, tamper ? { "x-intents-tamper": "1" } : {}),
    resume: (body: ContinueBody) => send<Answer>("/v1/intents/continue", body),
    read: (body: ReadBody) => send<ReadAnswer>("/v1/read", body),
    reads: (reads: BatchedRead[]) => send<ReadsAnswer>("/v1/reads", { reads }),
    /// The lamports that `transaction` spends on rent when the vault of `multisig` runs it.
    proposalRent: (multisig: string, transaction: unknown) =>
      send<{ rentCap: string }>("/v1/proposals/rent", { multisig, transaction }).then(
        (answer) => answer.rentCap
      ),
  };
}

function labelRoutes({ get }: ServiceTransport) {
  return {
    /// An organization's list by its id, such as `chewing.glass/assets`.
    labelList: (id: string) => get<LabelList>(`/v1/labels/${idPath(id)}`),
    book: (owner: string) => get<LabelList>(`/v1/labels/book/${owner}`),
    /// `lists` are organization lists, such as `chewing.glass/assets`, whose labels the displays
    /// print. No signed text prints them.
    walletHistory: (
      wallet: string,
      before: string | null,
      limit: number,
      lists: readonly string[] = []
    ) =>
      get<WalletHistory>(
        `/v1/wallets/${wallet}/history?limit=${limit}${before === null ? "" : `&before=${before}`}${
          lists.length === 0 ? "" : `&lists=${lists.map(encodeURIComponent).join(",")}`
        }`
      ),
  };
}

function privateBunkerRoutes({ get, send }: ServiceTransport) {
  return {
    privateBunker: (owner: string) => get<PrivateBunker>(`/v1/bunker/private/${owner}`),
    privateNotes: (owner: string, derivation: string) =>
      send<PrivateNotes>("/v1/bunker/private/notes", { owner, derivation }),
    /// `feePayer` pays the rent of the registration's record, which makes a proof register once.
    privateRegister: (owner: string, derivation: string, feePayer: string) =>
      send<PrivateRegistration>("/v1/bunker/private/register", { owner, derivation, feePayer }),
    privatePrepare: (body: {
      owner: string;
      derivation: string;
      feePayer: string;
      action: PrivateAction;
    }) => send<PrivatePrepared>("/v1/bunker/private/prepare", body),
    /// `proof` is the 256-byte proof, in base64.
    privateTransaction: (body: { call: PrivateCall; proof: string; feePayer: string }) =>
      send<BunkerTransaction>("/v1/bunker/private/transaction", body),
  };
}

/// The service's routes at `base`.
export function serviceClient(base: string) {
  const transport: ServiceTransport = {
    get: (path) => call(base, path),
    send: (path, body, headers) => post(base, path, body, headers),
  };

  return {
    ...registryRoutes(transport),
    ...intentRoutes(transport),
    ...labelRoutes(transport),
    ...privateBunkerRoutes(transport),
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
