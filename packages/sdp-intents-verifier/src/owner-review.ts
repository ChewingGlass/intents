import { encodeInput } from "#/codec";
import { VerifyError } from "#/error";
import { parseOwnerReview } from "#/responses";
import { getMultipleAccounts } from "#/rpc";
import type { Account, ReviewedExecution, ReviewedText } from "#/types";
import type { WasmModule } from "#/wasm";

/// The owner, the vault and the cluster of a review. The module derives the vault again from what
/// the request names, and refuses another vault.
export interface OwnerContext {
  owner: string;
  vault: string;
  cluster: string;
}

/// An open bunker and the index of its vault.
export interface BunkerVault {
  bunker: string;
  vaultIndex: number;
}

/// The create key that the page generated for an open, which names the bunker and vault 0.
export interface BunkerOpening {
  createKey: string;
}

export interface SettingsTerms {
  maxMessageAgeSeconds: number;
  issuedAt: number;
  expiresAt: number;
}

export type OwnerReviewRequest = OwnerContext &
  (
    | ({ kind: "open" } & BunkerOpening)
    | ({ kind: "cancel" } & BunkerVault)
    | ({ kind: "settings" } & BunkerVault & SettingsTerms)
    | (BunkerVault & {
        kind: "scope";
        add: string[];
        remove: string[];
        mode: string;
        issuedAt: number;
        expiresAt: number;
      })
    | (BunkerVault & {
        kind: "execute";
        lane: number;
        message: string;
        feePayer: string;
        relay: { recipient: string; mint: string; amount: string } | null;
        intent: { interface: string; implementation: string; inputs: Record<string, unknown> };
      })
  );

type Kind = OwnerReviewRequest["kind"];
const MAX_ROUNDS = 12;

export class ReviewedAuthorization<T extends Kind> {
  readonly #owner: string;
  #used = false;
  readonly kind: T;
  readonly text: string;
  readonly nonce: string;
  /// `false` for a text that a hardware wallet shows only as its hash, so the person reads it here.
  readonly hardwareReadable: boolean;
  readonly execution: ReviewedExecution | null;

  private constructor(
    owner: string,
    kind: T,
    reviewed: ReviewedText,
    execution: ReviewedExecution | null
  ) {
    this.#owner = owner;
    this.kind = kind;
    this.text = reviewed.text;
    this.nonce = reviewed.nonce;
    this.hardwareReadable = reviewed.hardwareReadable;
    this.execution =
      execution === null
        ? null
        : Object.freeze({
            display: execution.display,
            commitment: execution.commitment,
            guarantees: Object.freeze([...execution.guarantees]),
            coSigners: Object.freeze([...execution.coSigners]),
            keptOutputs: Object.freeze(
              execution.keptOutputs.map((output) => Object.freeze({ ...output }))
            ),
            movements: Object.freeze(
              execution.movements.map((movement) => Object.freeze({ ...movement }))
            ),
          });
    Object.freeze(this);
  }

  consume(owner: string): string {
    if (owner !== this.#owner || this.#used)
      throw new VerifyError("ownerAuthorization", "the owner authorization is unavailable");

    this.#used = true;
    return this.text;
  }

  static async verify<T extends OwnerReviewRequest>(
    module: WasmModule,
    request: T,
    candidate: string,
    rpc: string
  ): Promise<ReviewedAuthorization<T["kind"]>> {
    const { owner, kind } = request;
    const message = new TextEncoder().encode(JSON.stringify(request));
    const accounts = new Map<string, Account | null>();

    for (let round = 0; round < MAX_ROUNDS; round += 1) {
      const result = parseOwnerReview(
        module.call(encodeInput(message, accounts, []), "ownerReview")
      );
      if ("reviewed" in result) {
        if (
          result.reviewed.text !== candidate ||
          (kind === "execute") !== (result.execution !== null)
        )
          throw new VerifyError(
            "ownerAuthorization",
            "the service returned another owner authorization"
          );

        return new ReviewedAuthorization(owner, kind, result.reviewed, result.execution);
      }

      if (result.fetch.length === 0)
        throw new VerifyError(
          "ownerAuthorization",
          "the owner authorization needs unavailable accounts"
        );

      const fetched = await getMultipleAccounts(rpc, result.fetch);
      for (const [index, address] of result.fetch.entries()) {
        accounts.set(address, fetched[index] ?? null);
      }
    }

    throw new VerifyError("ownerAuthorization", "the owner authorization needs more account reads");
  }
}
