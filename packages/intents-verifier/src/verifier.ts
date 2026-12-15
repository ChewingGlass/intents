import { encodeInput } from "#/codec";
import { VerifyError } from "#/error";
import { type ProvenTransaction, provenTransaction } from "#/proven";
import { ApprovedRelayTransaction } from "#/relay";
import {
  parseIntentAmounts,
  parseLanded,
  parseOwnerMessages,
  parseProgramAddress,
  parseRegistryInterface,
  parseSignedVectorText,
  parseStep,
} from "#/responses";
import { getMultipleAccounts } from "#/rpc";
import { ReviewedTransaction, type SigningReviewRequest } from "#/signing-review";
import { SigningAccounts, type SigningRpc } from "#/signing-rpc";
import type {
  Account,
  LandedIntentInput,
  LandedIntentOutputs,
  OwnerMessages,
  ReviewedVectorText,
  SignedVectorText,
  VectorApproval,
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
  /// caller knows, such as its plan's `intents` and `flowIntent`: a private intent and a flow's
  /// intent go onchain with inputs blanked, so each renders from the one of them that blanks to it.
  /// `book` is the signer's book of labels, as the plan request names it in `labels`. A signer uses
  /// `verifyMessage` to check the sources of the accounts.
  step(
    message: Uint8Array,
    accounts: ReadonlyMap<string, Account | null>,
    intents: readonly Uint8Array[] = [],
    book?: string
  ): VerifyStep {
    const input = encodeInput(message, accounts, intents, book);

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
    const signed = btoa(String.fromCharCode(...signedMessage));
    const input = new TextEncoder().encode(JSON.stringify({ owner, text, signedMessage: signed }));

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
    const accounts = new Map<string, Account | null>();

    for (let round = 0; round < MAX_ROUNDS; round += 1) {
      const step = parseIntentAmounts(
        this.#module.call(encodeInput(request, accounts, []), "intentAmounts")
      );
      if ("inputs" in step) return step.inputs;
      if (step.fetch.length === 0) break;

      const fetched = await getMultipleAccounts(rpc, step.fetch);
      for (const [index, address] of step.fetch.entries()) {
        accounts.set(address, fetched[index] ?? null);
      }
    }

    throw new VerifyError("intentAmounts", "the intent amounts need more account reads");
  }

  /// What a landed transaction reports for each intent: `transaction` is RPC's `getTransaction`
  /// answer with the transaction in base64. A landed output is an accounting value from the
  /// transaction's events and token balances, which nothing onchain checks.
  landed(transaction: unknown, intents: readonly LandedIntentInput[]): LandedIntentOutputs[] {
    const input = new TextEncoder().encode(JSON.stringify({ transaction, intents }));

    return parseLanded(this.#module.call(input, "landed"));
  }

  /// The program address of `seeds` under `program`, derived here rather than read from a service,
  /// so a page reads the account that the program uses.
  programAddress(program: string, seeds: readonly Uint8Array[]): string {
    const encoded = seeds.map((seed) => btoa(String.fromCharCode(...seed)));
    const input = new TextEncoder().encode(JSON.stringify({ program, seeds: encoded }));

    return parseProgramAddress(this.#module.call(input, "programAddress"));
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
              data: btoa(Array.from(account.data, (byte) => String.fromCharCode(byte)).join("")),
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

  /// The bytes that `owner` signs, built here rather than read from a service, so a wallet signs
  /// only bytes that the page knows: the derivation message, and the padded `text` of a spend.
  ownerMessages(owner: string, text?: string): OwnerMessages {
    const input = new TextEncoder().encode(
      JSON.stringify(text === undefined ? { owner } : { owner, text })
    );

    return parseOwnerMessages(this.#module.call(input, "ownerMessages"));
  }

  /// Refuses `message` unless it proves `expected`, the message that the plan shows, with every
  /// instruction in a checked segment. A signer calls this before it signs.
  async verifyMessage(
    message: Uint8Array,
    expected: string,
    rpc: SigningRpc,
    intents: readonly Uint8Array[] = [],
    book?: string
  ): Promise<ProvenTransaction> {
    const bytes = message.slice();
    const known = intents.map((intent) => intent.slice());
    const signingAccounts = await SigningAccounts.open(rpc);

    return provenTransaction(
      await this.#inspectMessage(bytes, signingAccounts, known, book),
      expected
    );
  }

  /// What `message` proves, and the instructions that no segment holds, for display. It refuses
  /// nothing.
  inspectMessage(
    message: Uint8Array,
    rpc: string,
    intents: readonly Uint8Array[] = [],
    book?: string
  ): Promise<VerifiedTransaction> {
    return this.#inspectMessage(message, rpc, intents, book);
  }

  async #inspectMessage(
    message: Uint8Array,
    rpc: string | SigningAccounts,
    intents: readonly Uint8Array[],
    book?: string
  ): Promise<VerifiedTransaction> {
    const accounts = new Map<string, Account | null>();

    for (let round = 0; round < MAX_ROUNDS; round += 1) {
      const step = this.step(message, accounts, intents, book);

      if ("verified" in step) return step.verified;

      const fetched =
        typeof rpc === "string"
          ? await getMultipleAccounts(rpc, step.fetch)
          : await rpc.read(step.fetch);
      for (const [index, address] of step.fetch.entries()) {
        accounts.set(address, fetched[index] ?? null);
      }
    }

    throw new VerifyError(
      "tooManyRounds",
      `the verifier asked for accounts in more than ${MAX_ROUNDS} rounds`
    );
  }
}
