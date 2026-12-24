import { base64Of, encodeInput } from "#/codec";
import { VerifyError } from "#/error";
import { parseSigningReview } from "#/responses";
import { fetchRounds } from "#/rounds";
import { SigningAccounts, type SigningRpc } from "#/signing-rpc";
import type { ReviewedSigning, VerifiedTransaction } from "#/types";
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
    const input = new TextEncoder().encode(
      JSON.stringify({ ...request, message: base64Of(bytes) })
    );
    const signingAccounts = await SigningAccounts.open(rpc);
    const reviewed = await fetchRounds(
      (accounts) => {
        const result = parseSigningReview(
          module.call(encodeInput(input, accounts, []), "signingReview")
        );
        return "reviewed" in result ? { answer: result.reviewed } : result;
      },
      (addresses) => signingAccounts.read(addresses),
      MAX_ROUNDS,
      () => new VerifyError("signingReview", "the transaction review needs more account reads")
    );

    return new ReviewedTransaction(bytes, reviewed);
  }
}
