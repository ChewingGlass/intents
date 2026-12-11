import { encodeInput } from "#/codec";
import { VerifyError } from "#/error";
import { type OwnerReviewRequest, ReviewedAuthorization } from "#/owner-review";
import { type ProvenTransaction, provenTransaction } from "#/proven";
import { ApprovedRelayTransaction } from "#/relay";
import {
  parseBunker,
  parseIntentAmounts,
  parseLanded,
  parseOwnedBunkers,
  parseOwnerMessages,
  parseOwnerSignatureStep,
  parseProgramAddress,
  parseRegistryInterface,
  parseSignedMessage,
  parseStep,
} from "#/responses";
import { getMultipleAccounts } from "#/rpc";
import { ReviewedTransaction, type SigningReviewRequest } from "#/signing-review";
import { SigningAccounts, type SigningRpc } from "#/signing-rpc";
import type {
  Account,
  BunkerAddresses,
  BunkerApproval,
  BunkerSource,
  LandedIntentInput,
  LandedIntentOutputs,
  OwnedBunker,
  OwnedBunkersStep,
  OwnerMessages,
  OwnerSignature,
  OwnerSignatureCheck,
  OwnerSignatureStep,
  VerifiedTransaction,
  VerifyStep,
} from "#/types";
import { WasmModule } from "#/wasm";

const MAX_ROUNDS = 9;
/// The bunker and the key account come in one round.
const OWNER_SIGNATURE_ROUNDS = 2;
/// The key account comes in one round, and the bunkers that it lists in the next.
const OWNED_BUNKERS_ROUNDS = 3;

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
  /// `@sdp/intents-verifier/verifier.wasm`, because `fetch` does not read files.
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

  approveBunkerRelay(
    message: Uint8Array,
    rpc: string,
    approvals: readonly BunkerApproval[]
  ): Promise<ApprovedRelayTransaction | null> {
    return ApprovedRelayTransaction.verify(this.#module, message, rpc, approvals);
  }

  reviewOwnerAuthorization<T extends OwnerReviewRequest>(
    request: T,
    candidateText: string,
    rpc: string
  ): Promise<ReviewedAuthorization<T["kind"]>> {
    return ReviewedAuthorization.verify(this.#module, request, candidateText, rpc);
  }

  reviewTransaction(
    message: Uint8Array,
    request: SigningReviewRequest,
    rpc: SigningRpc
  ): Promise<ReviewedTransaction> {
    return ReviewedTransaction.verify(this.#module, message, request, rpc);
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

  /// The bunker and the vault of `source`, derived here rather than read from a service, so a page
  /// never labels an address that a service names as the owner's own.
  bunker(source: BunkerSource): BunkerAddresses {
    const input = new TextEncoder().encode(JSON.stringify(source));

    return parseBunker(this.#module.call(input, "bunker"));
  }

  /// The bunkers of `owner` of `ownerKind`: each bunker that the owner's key account lists and that
  /// still names the owner, at its default vault. The module derives the key account and each vault,
  /// and reads the accounts that it asks `rpc` for.
  async ownedBunkers(owner: string, ownerKind: number, rpc: string): Promise<OwnedBunker[]> {
    const accounts = new Map<string, Account | null>();

    for (let round = 0; round < OWNED_BUNKERS_ROUNDS; round += 1) {
      const step = this.ownedBunkersStep(owner, ownerKind, accounts);
      if ("bunkers" in step) return step.bunkers;

      const fetched = await getMultipleAccounts(rpc, step.fetch);
      for (const [index, address] of step.fetch.entries()) {
        accounts.set(address, fetched[index] ?? null);
      }
    }

    throw new VerifyError("ownedBunkers", "the list of bunkers needs more account reads");
  }

  /// One step of `ownedBunkers` with no IO. `accounts` holds every account that the earlier steps
  /// asked for.
  ownedBunkersStep(
    owner: string,
    ownerKind: number,
    accounts: ReadonlyMap<string, Account | null>
  ): OwnedBunkersStep {
    const request = new TextEncoder().encode(JSON.stringify({ owner, ownerKind }));

    return parseOwnedBunkers(this.#module.call(encodeInput(request, accounts, []), "ownedBunkers"));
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

  /// The owner's signature of `text`, from what the owner's wallet returned. The wallet signed the
  /// text itself, or a Solana off-chain message whose content is the text and whose signers include
  /// the owner, as a wallet does for a Ledger. The signature must verify over the bytes that the
  /// wallet signed, with the scheme of the kind that the chain records for `owner`
  /// (`checkOwnerSignature`). Any other answer throws `signedMessage`, and a kind that the module
  /// does not check throws `unknownOwnerKind`. `bunker` is the bunker that the text runs, whose
  /// account records the kind once it is open.
  async ownerSignature(
    owner: string,
    text: string,
    signed: { signature: Uint8Array; signedMessage: Uint8Array },
    rpc: string,
    bunker: string | null = null
  ): Promise<OwnerSignature> {
    const input = new TextEncoder().encode(
      JSON.stringify({ owner, text, signedMessage: base64(signed.signedMessage) })
    );
    const form = parseSignedMessage(this.#module.call(input, "signedMessage"));
    const check = await this.checkOwnerSignature(
      owner,
      signed.signedMessage,
      signed.signature,
      rpc,
      bunker
    );

    switch (check.kind) {
      case "verified":
        return Object.freeze({
          ...form,
          signature: Uint8Array.from(signed.signature),
          ownerKind: check.ownerKind,
        });
      case "wrongOwnerSignature":
        throw new VerifyError("signedMessage", check.message);
      case "unknownOwnerKind":
        throw new VerifyError(check.kind, check.message);
    }
  }

  /// Checks `signature` over `message` with the module's code for the scheme of the owner's kind,
  /// which is the code that the bunker runs. The module reads the kind and any stored key from the
  /// accounts that it asks `rpc` for: the kind from `bunker` when it is open, and else from the
  /// owner's key account.
  async checkOwnerSignature(
    owner: string,
    message: Uint8Array,
    signature: Uint8Array,
    rpc: string,
    bunker: string | null = null
  ): Promise<OwnerSignatureCheck> {
    const accounts = new Map<string, Account | null>();

    for (let round = 0; round < OWNER_SIGNATURE_ROUNDS; round += 1) {
      const step = this.ownerSignatureStep(owner, message, signature, accounts, bunker);
      if ("check" in step) return step.check;

      const fetched = await getMultipleAccounts(rpc, step.fetch);
      for (const [index, address] of step.fetch.entries()) {
        accounts.set(address, fetched[index] ?? null);
      }
    }

    throw new VerifyError("ownerAccount", "the owner signature check needs more account reads");
  }

  /// One step of `checkOwnerSignature` with no IO. `accounts` holds every account that the earlier
  /// steps asked for.
  ownerSignatureStep(
    owner: string,
    message: Uint8Array,
    signature: Uint8Array,
    accounts: ReadonlyMap<string, Account | null>,
    bunker: string | null = null
  ): OwnerSignatureStep {
    const named = { identity: owner, message: base64(message), signature: base64(signature) };
    const request = new TextEncoder().encode(
      JSON.stringify(bunker === null ? named : { ...named, bunker })
    );

    return parseOwnerSignatureStep(
      this.#module.call(encodeInput(request, accounts, []), "ownerSignature")
    );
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

function base64(bytes: Uint8Array): string {
  return btoa(Array.from(bytes, (byte) => String.fromCharCode(byte)).join(""));
}
