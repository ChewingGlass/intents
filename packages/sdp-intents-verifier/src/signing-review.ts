import { encodeInput } from "#/codec";
import { VerifyError } from "#/error";
import type { BunkerOpening, OwnerContext } from "#/owner-review";
import { parseSigningReview } from "#/responses";
import { getMultipleAccounts } from "#/rpc";
import { SigningAccounts, type SigningRpc } from "#/signing-rpc";
import type {
  Account,
  ReviewedFlowStep,
  ReviewedSigning,
  SignedForm,
  VerifiedTransaction,
} from "#/types";
import type { WasmModule } from "#/wasm";

type Administration = OwnerContext & { feePayer: string };

/// The owner's signature of the open text, which an open carries. The open's signers are the fee
/// payer and the create key.
interface OwnerOpen {
  ownerKind: number;
  signature: string;
  signedForm: SignedForm;
}

export type FlowCursor =
  | { kind: "forward" | "recovery"; next: number; key: string | null }
  | { kind: "complete" };

export type SigningReviewRequest =
  | { kind: "registry"; request: object; flow: FlowCursor }
  | (Administration & BunkerOpening & OwnerOpen & { kind: "open" });

const MAX_ROUNDS = 12;

export class ReviewedTransaction {
  readonly #message: Uint8Array;
  readonly signers: readonly string[];
  readonly verified: VerifiedTransaction | null;
  readonly known: readonly string[];
  readonly book: string | null;
  readonly flow: Readonly<ReviewedFlowStep> | null;

  private constructor(message: Uint8Array, reviewed: ReviewedSigning) {
    this.#message = message;
    this.signers = Object.freeze([...reviewed.signers]);
    this.verified = reviewed.verified;
    this.known = Object.freeze([...reviewed.known]);
    this.book = reviewed.book;
    this.flow = reviewed.flow === null ? null : Object.freeze({ ...reviewed.flow });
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
    const signingAccounts = request.kind === "registry" ? await SigningAccounts.open(rpc) : null;

    for (let round = 0; round < MAX_ROUNDS; round += 1) {
      const result = parseSigningReview(
        module.call(encodeInput(input, accounts, []), "signingReview")
      );
      if ("reviewed" in result) return new ReviewedTransaction(bytes, result.reviewed);

      const fetched =
        signingAccounts === null
          ? await getMultipleAccounts(typeof rpc === "string" ? rpc : rpc.primary, result.fetch)
          : await signingAccounts.read(result.fetch);
      for (const [index, address] of result.fetch.entries()) {
        accounts.set(address, fetched[index] ?? null);
      }
    }

    throw new VerifyError("signingReview", "the transaction review needs more account reads");
  }
}
