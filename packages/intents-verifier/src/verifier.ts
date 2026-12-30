import { base64Of, encodeInput } from "#/codec";
import { VerifyError } from "#/error";
import { type ProvenTransaction, provenTransaction } from "#/proven";
import { ApprovedRelayTransaction } from "#/relay";
import {
  parseGuardSteps,
  parseIntentAmounts,
  parseInterfaceKey,
  parseLanded,
  parseProgramAddress,
  parseRegistryInterface,
  parseSignedVectorText,
  parseStatedAction,
  parseStep,
  parseVectorWallet,
  type StatedAction,
} from "#/responses";
import { fetchRounds } from "#/rounds";
import { getMultipleAccounts } from "#/rpc";
import { ReviewedTransaction, type SigningReviewRequest } from "#/signing-review";
import { SigningAccounts, type SigningRpc } from "#/signing-rpc";
import type {
  Account,
  GuardStep,
  LandedIntentInput,
  LandedIntentOutputs,
  ReviewedVectorText,
  SignedVectorText,
  VectorAccountInput,
  VectorApproval,
  VectorWalletIdentity,
  VerifiedTransaction,
  VerifyStep,
} from "#/types";
import { reviewVectorText, type VectorTextReviewRequest } from "#/vector-text-review";
import { WasmModule } from "#/wasm";

const MAX_ROUNDS = 9;

export interface IntentAmountsRequest {
  interface: string;
  implementation: string;
  inputs: Record<string, unknown>;
}

/// Intents with exact versions, and the payers that the text names: the fee payer and the system
/// wallet that pays the rent.
export interface GuardStepsRequest {
  intents: readonly IntentAmountsRequest[];
  feePayer: string;
  rentPayer: string;
}

export class Verifier {
  readonly #module: WasmModule;

  private constructor(module: WasmModule) {
    this.#module = module;
  }

  /// Loads the module from its bytes, or fetches it from a URL. In Node, pass the bytes of
  /// `@intents/verifier/verifier.wasm`, because `fetch` does not read files.
  static async load(module: BufferSource | URL | string): Promise<Verifier> {
    return new Verifier(await WasmModule.load(module));
  }

  /// allow-verbose: a public API whose body delegates to the module.
  /// One step with no IO: the accounts to fetch next, or what `message` proves. `accounts` holds
  /// every account that the earlier steps asked for. `intents` are the whole intents that the
  /// caller knows, such as its plan's `intents`: a private intent goes onchain with inputs blanked,
  /// so it renders from the whole intent that blanks to it.
  /// Each message prints the labels of the book that its `execute` names, and the own labels of a
  /// principal that `reviewer` holds: the accounts that the signer signs as, as its plan request
  /// names them. A signer uses `verifyMessage` to check the sources of the accounts.
  step(
    message: Uint8Array,
    accounts: ReadonlyMap<string, Account | null>,
    intents: readonly Uint8Array[] = [],
    reviewer: readonly string[] = []
  ): VerifyStep {
    const input = encodeInput(message, accounts, intents, reviewer);

    return parseStep(this.#module.call(input, "verify"));
  }

  reviewTransaction(
    message: Uint8Array,
    request: SigningReviewRequest,
    rpc: SigningRpc
  ): Promise<ReviewedTransaction> {
    return ReviewedTransaction.verify(this.#module, message, request, rpc);
  }

  /// Renders a Vector wallet's text from the prepared transaction and the signer's own reads, and
  /// requires the service's text byte for byte. A wallet signs only `text` of the answer.
  reviewVectorText(request: VectorTextReviewRequest, rpc: SigningRpc): Promise<ReviewedVectorText> {
    return reviewVectorText(this.#module, request, rpc);
  }

  /// The form of `signedMessage`, the bytes that the Ed25519 `owner`'s wallet signed for `text`: the
  /// text, or an off-chain message of the text that names the owner. Any other bytes throw
  /// `signedMessage`, whose message names what the wallet signed.
  vectorSignedMessage(owner: string, text: string, signedMessage: Uint8Array): SignedVectorText {
    const input = new TextEncoder().encode(
      JSON.stringify({ owner, text, signedMessage: base64Of(signedMessage) })
    );

    return parseSignedVectorText(this.#module.call(input, "vectorSignedMessage"));
  }

  /// Refuses a submitted Vector transaction unless it is the reviewed one with the owner's
  /// signature. A key that the page generated for a new account signs only the answer.
  approveVectorRelay(
    message: Uint8Array,
    rpc: string,
    approval: VectorApproval
  ): Promise<ApprovedRelayTransaction> {
    return ApprovedRelayTransaction.verify(this.#module, message, rpc, approval);
  }

  /// Converts each decimal using the mint that the registry's recipe derives for the intent.
  async resolveIntentAmounts(
    intent: IntentAmountsRequest,
    payer: string,
    rpc: string
  ): Promise<IntentAmountsRequest["inputs"]> {
    const request = new TextEncoder().encode(JSON.stringify({ intent, payer }));

    return fetchRounds(
      (accounts) => {
        const step = parseIntentAmounts(
          this.#module.call(encodeInput(request, accounts, []), "intentAmounts")
        );
        return "inputs" in step ? { answer: step.inputs } : step;
      },
      (addresses) => getMultipleAccounts(rpc, addresses),
      MAX_ROUNDS,
      () => new VerifyError("intentAmounts", "the intent amounts need more account reads")
    );
  }

  /// The interface key of each intent of `request`, and the action that a schedule of it states, for
  /// a step that the service cannot prepare before its schedule. Each intent names exact versions.
  guardSteps(request: GuardStepsRequest, rpc: string): Promise<GuardStep[]> {
    const input = new TextEncoder().encode(JSON.stringify(request));

    return fetchRounds(
      (accounts) => {
        const step = parseGuardSteps(
          this.#module.call(encodeInput(input, accounts, []), "guardSteps")
        );
        return "guardSteps" in step ? { answer: step.guardSteps } : step;
      },
      (addresses) => getMultipleAccounts(rpc, addresses),
      MAX_ROUNDS,
      () => new VerifyError("guardSteps", "the guard steps need more account reads")
    );
  }

  /// What a landed transaction reports for each intent: `transaction` is RPC's `getTransaction`
  /// answer. A measured output is an accounting value from the
  /// transaction's token balances, which nothing onchain checks.
  landed(transaction: unknown, intents: readonly LandedIntentInput[]): LandedIntentOutputs[] {
    const input = new TextEncoder().encode(JSON.stringify({ transaction, intents }));

    return parseLanded(this.#module.call(input, "landed"));
  }

  /// The action that a schedule states, from the stated value in base64 that the guard's counter
  /// holds.
  statedAction(action: string, rpc: string): Promise<StatedAction> {
    const input = new TextEncoder().encode(JSON.stringify({ action }));

    return fetchRounds(
      (accounts) => {
        const step = parseStatedAction(
          this.#module.call(encodeInput(input, accounts, []), "statedAction")
        );
        return "stated" in step ? { answer: step.stated } : step;
      },
      (addresses) => getMultipleAccounts(rpc, addresses),
      MAX_ROUNDS,
      () => new VerifyError("statedAction", "the stated action needs more account reads")
    );
  }

  /// The scope key of `interface`, named as `<id>@^<major>`, which a guard's timing rule names.
  interfaceKey(interface_: string): string {
    const input = new TextEncoder().encode(JSON.stringify({ interface: interface_ }));

    return parseInterfaceKey(this.#module.call(input, "interfaceKey"));
  }

  /// The program address of `seeds` under `program`, derived here rather than read from a service,
  /// so a page reads the account that the program uses.
  programAddress(program: string, seeds: readonly Uint8Array[]): string {
    const encoded = seeds.map(base64Of);
    const input = new TextEncoder().encode(JSON.stringify({ program, seeds: encoded }));

    return parseProgramAddress(this.#module.call(input, "programAddress"));
  }

  /// The identity that a Vector account stores. An account that Vector does not own, or that holds
  /// no opened wallet, throws a `VerifyError` named `vectorWallet`.
  vectorWallet({ data, ...account }: VectorAccountInput): VectorWalletIdentity {
    const input = new TextEncoder().encode(JSON.stringify({ ...account, data: base64Of(data) }));

    return parseVectorWallet(this.#module.call(input, "vectorWallet"));
  }

  async registryInterfaces(
    references: readonly string[],
    organizations: readonly string[],
    rpc: string
  ): Promise<Record<string, unknown>[]> {
    const encode = (request: unknown) => new TextEncoder().encode(JSON.stringify(request));
    const addresses = references.map((reference) =>
      parseProgramAddress(this.#module.call(encode({ reference }), "registryInterface"))
    );
    const accounts = await getMultipleAccounts(rpc, addresses, "confirmed");

    return references.map((reference, index) => {
      const account = accounts[index];
      const data =
        account == null
          ? null
          : {
              address: addresses[index],
              owner: account.owner,
              data: base64Of(account.data),
            };
      return parseRegistryInterface(
        this.#module.call(
          encode({
            reference,
            organizations,
            account: data,
          }),
          "registryInterface"
        )
      );
    });
  }

  /// Refuses `message` unless it proves `expected`, the message that the plan shows, with every
  /// instruction in a checked segment. A signer calls this before it signs. `reviewer` is the
  /// account that the signer signs as, which its plan request names too. A text that prints the
  /// labels of a book that is not the reviewer's own fails with `notReviewersBook`.
  async verifyMessage(
    message: Uint8Array,
    expected: string,
    rpc: SigningRpc,
    intents: readonly Uint8Array[] = [],
    reviewer: readonly string[] = []
  ): Promise<ProvenTransaction> {
    const bytes = message.slice();
    const known = intents.map((intent) => intent.slice());
    const signingAccounts = await SigningAccounts.open(rpc);
    const verified = await this.#inspectMessage(bytes, signingAccounts, known, reviewer);

    return provenTransaction(verified, expected);
  }

  /// What `message` proves, and the instructions that no segment holds, for display. It refuses
  /// nothing.
  inspectMessage(
    message: Uint8Array,
    rpc: string,
    intents: readonly Uint8Array[] = [],
    reviewer: readonly string[] = []
  ): Promise<VerifiedTransaction> {
    return this.#inspectMessage(message, rpc, intents, reviewer);
  }

  async #inspectMessage(
    message: Uint8Array,
    rpc: string | SigningAccounts,
    intents: readonly Uint8Array[],
    reviewer: readonly string[]
  ): Promise<VerifiedTransaction> {
    return fetchRounds(
      (accounts) => {
        const step = this.step(message, accounts, intents, reviewer);
        return "verified" in step ? { answer: step.verified } : step;
      },
      (addresses) =>
        typeof rpc === "string" ? getMultipleAccounts(rpc, addresses) : rpc.read(addresses),
      MAX_ROUNDS,
      () =>
        new VerifyError(
          "tooManyRounds",
          `the verifier asked for accounts in more than ${MAX_ROUNDS} rounds`
        )
    );
  }
}
