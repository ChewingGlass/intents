import { encodeInput } from "#/codec";
import { VerifyError } from "#/error";
import { parseVectorTextReview } from "#/responses";
import { SigningAccounts, type SigningRpc } from "#/signing-rpc";
import type { Account, ReviewedVectorText } from "#/types";
import type { WasmModule } from "#/wasm";

/// What a Vector wallet asked for, and what `POST /v1/vector-wallets/prepare` answered.
export interface VectorTextReviewRequest {
  /// The network that the wallet signs for, such as `devnet`. It never comes from the service.
  cluster: string;
  /// The Vector account and the owner key text, as the wallet knows them.
  wallet: string;
  signer: string;
  /// The `plan` and the `relay` choice that the wallet sent to prepare.
  plan: object;
  relay: boolean;
  /// The payer of the page, which writes the signature buffer of a relayed ML-DSA-44 text.
  signatureWriter?: string;
  /// The `text` and the unsigned `message` of the service's answer.
  text: string;
  message: string;
}

const MAX_ROUNDS = 12;

export async function reviewVectorText(
  module: WasmModule,
  request: VectorTextReviewRequest,
  rpc: SigningRpc
): Promise<ReviewedVectorText> {
  const input = new TextEncoder().encode(JSON.stringify({ ...request, kind: "vector" }));
  const accounts = new Map<string, Account | null>();
  let signingAccounts: SigningAccounts | null = null;

  for (let round = 0; round < MAX_ROUNDS; round += 1) {
    const result = parseVectorTextReview(
      module.call(encodeInput(input, accounts, []), "signingReview")
    );
    if ("reviewed" in result) {
      if (result.reviewed.text !== request.text) {
        throw new VerifyError("signingReview", "the reviewed text is not the service's text");
      }

      return result.reviewed;
    }

    signingAccounts ??= await SigningAccounts.open(rpc);
    const fetched = await signingAccounts.read(result.fetch);
    for (const [index, address] of result.fetch.entries()) {
      accounts.set(address, fetched[index] ?? null);
    }
  }

  throw new VerifyError("signingReview", "the Vector text review needs more account reads");
}
