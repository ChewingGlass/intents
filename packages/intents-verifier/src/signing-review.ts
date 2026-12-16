import { encodeInput } from "#/codec";
import { VerifyError } from "#/error";
import { parseSigningReview } from "#/responses";
import { SigningAccounts, type SigningRpc } from "#/signing-rpc";
import type { Account, ReviewedSigning, VerifiedTransaction } from "#/types";
import type { WasmModule } from "#/wasm";

export interface SigningReviewRequest {
  kind: "registry";
  request: object;
}

const MAX_ROUNDS = 12;

export class ReviewedTransaction {
  readonly #message: Uint8Array;
  readonly signers: readonly string[];
  readonly verified: VerifiedTransaction | null;
  readonly known: readonly string[];
  readonly book: string | null;

  private constructor(message: Uint8Array, reviewed: ReviewedSigning) {
    this.#message = message;
    this.signers = Object.freeze([...reviewed.signers]);
    this.verified = reviewed.verified;
    this.known = Object.freeze([...reviewed.known]);
    this.book = reviewed.book;
    Object.freeze(this);
  }

  message(): Uint8Array {
    return this.#message.slice();
  }

  static async verify(
    module: WasmModule,
    message: Uint8Array,
    request: SigningReviewRequest,
    rpc: SigningRpc
  ): Promise<ReviewedTransaction> {
    const bytes = message.slice();
    const encoded = btoa(String.fromCharCode(...bytes));
    const input = new TextEncoder().encode(JSON.stringify({ ...request, message: encoded }));
    const accounts = new Map<string, Account | null>();
    const signingAccounts = await SigningAccounts.open(rpc);

    for (let round = 0; round < MAX_ROUNDS; round += 1) {
      const result = parseSigningReview(
        module.call(encodeInput(input, accounts, []), "signingReview")
      );
      if ("reviewed" in result) return new ReviewedTransaction(bytes, result.reviewed);

      const fetched = await signingAccounts.read(result.fetch);
      for (const [index, address] of result.fetch.entries()) {
        accounts.set(address, fetched[index] ?? null);
      }
    }

    throw new VerifyError("signingReview", "the transaction review needs more account reads");
  }
}
