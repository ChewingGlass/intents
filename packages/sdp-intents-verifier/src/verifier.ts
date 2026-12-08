import { encodeInput } from "#/codec";
import { VerifyError } from "#/error";
import { type OwnerReviewRequest, ReviewedAuthorization } from "#/owner-review";
import { ApprovedRelayTransaction } from "#/relay";
import {
  parseBunker,
  parseLanded,
  parseOwnerMessages,
  parseProgramAddress,
  parseRegistryInterface,
  parseSignedMessage,
  parseStep,
} from "#/responses";
import { getMultipleAccounts } from "#/rpc";
import { ReviewedTransaction, type SigningReviewRequest } from "#/signing-review";
import type {
  Account,
  BunkerAddresses,
  BunkerApproval,
  LandedIntentInput,
  LandedIntentOutputs,
  OwnerMessages,
  OwnerSignature,
  VerifiedTransaction,
  VerifyStep,
} from "#/types";
import { WasmModule } from "#/wasm";

const MAX_ROUNDS = 9;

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

  /// One step with no IO: the accounts to fetch next, or what `message` proves. `accounts` holds
  /// every account that the earlier steps asked for. `intents` are the whole intents that the
  /// caller knows, such as its plan's `intents` and `flowIntent`: a private intent and a flow's
  /// intent go onchain with inputs blanked, so each renders from the one of them that blanks to it.
  /// `book` is the signer's book of labels, as the plan request names it in `labels`.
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
    rpc: string
  ): Promise<ReviewedTransaction> {
    return ReviewedTransaction.verify(this.#module, message, request, rpc);
  }

  /// What a landed transaction reports for each intent: `transaction` is RPC's `getTransaction`
  /// answer with the transaction in base64. A landed output is an accounting value from the
  /// transaction's events and token balances, which nothing onchain checks.
  landed(transaction: unknown, intents: readonly LandedIntentInput[]): LandedIntentOutputs[] {
    const input = new TextEncoder().encode(JSON.stringify({ transaction, intents }));

    return parseLanded(this.#module.call(input, "landed"));
  }

  /// The bunker and the vault of `owner`, derived here rather than read from a service, so a page
  /// never labels an address that a service names as the owner's own.
  bunker(owner: string): BunkerAddresses {
    const input = new TextEncoder().encode(JSON.stringify({ owner }));

    return parseBunker(this.#module.call(input, "bunker"));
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

  /// The owner's signature of `text`, from what a wallet's `solana:signMessage` returned. The
  /// wallet signed the text itself, or a Solana off-chain message whose content is the text and
  /// whose signers include the owner, as a wallet does for a Ledger. The signature must verify over
  /// the bytes that the wallet signed. Any other answer throws `signedMessage`.
  async ownerSignature(
    owner: { address: string; publicKey: Uint8Array },
    text: string,
    signed: { signature: Uint8Array; signedMessage: Uint8Array }
  ): Promise<OwnerSignature> {
    const input = new TextEncoder().encode(
      JSON.stringify({
        owner: owner.address,
        text,
        signedMessage: btoa(
          Array.from(signed.signedMessage, (byte) => String.fromCharCode(byte)).join("")
        ),
      })
    );
    const form = parseSignedMessage(this.#module.call(input, "signedMessage"));

    if (!(await verifiesOver(owner.publicKey, signed.signedMessage, signed.signature)))
      throw new VerifyError(
        "signedMessage",
        "a signature that does not verify over the bytes it signed"
      );

    return Object.freeze({ ...form, signature: Uint8Array.from(signed.signature) });
  }

  /// Runs each step, and answers its fetches with `getMultipleAccounts` on `rpc`.
  async verifyMessage(
    message: Uint8Array,
    rpc: string,
    intents: readonly Uint8Array[] = [],
    book?: string
  ): Promise<VerifiedTransaction> {
    const accounts = new Map<string, Account | null>();

    for (let round = 0; round < MAX_ROUNDS; round += 1) {
      const step = this.step(message, accounts, intents, book);

      if ("verified" in step) return step.verified;

      const fetched = await getMultipleAccounts(rpc, step.fetch);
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

async function verifiesOver(
  publicKey: Uint8Array,
  message: Uint8Array,
  signature: Uint8Array
): Promise<boolean> {
  if (signature.length !== 64) return false;

  const key = await crypto.subtle.importKey("raw", Uint8Array.from(publicKey), "Ed25519", false, [
    "verify",
  ]);

  return crypto.subtle.verify("Ed25519", key, Uint8Array.from(signature), Uint8Array.from(message));
}
