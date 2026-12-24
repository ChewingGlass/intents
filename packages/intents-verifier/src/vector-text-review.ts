import { encodeInput } from "#/codec";
import { VerifyError } from "#/error";
import { parseVectorTextReview } from "#/responses";
import { fetchRounds } from "#/rounds";
import { SigningAccounts, type SigningRpc } from "#/signing-rpc";
import type { ReviewedVectorText } from "#/types";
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
  let signingAccounts: SigningAccounts | null = null;
  const reviewed = await fetchRounds(
    (accounts) => {
      const result = parseVectorTextReview(
        module.call(encodeInput(input, accounts, []), "signingReview")
      );
      return "reviewed" in result ? { answer: result.reviewed } : result;
    },
    async (addresses) => {
      signingAccounts ??= await SigningAccounts.open(rpc);
      return signingAccounts.read(addresses);
    },
    MAX_ROUNDS,
    () => new VerifyError("signingReview", "the Vector text review needs more account reads")
  );
  if (reviewed.text !== request.text) {
    throw new VerifyError("signingReview", "the reviewed text is not the service's text");
  }

  return reviewed;
}
