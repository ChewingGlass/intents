import { encodeInput } from "#/codec";
import { VerifyError } from "#/error";
import { parseVectorRelay } from "#/responses";
import { getMultipleAccounts } from "#/rpc";
import type { Account, VectorApproval, VectorRelay } from "#/types";
import type { WasmModule } from "#/wasm";

const MAX_ROUNDS = 3;

/// A submitted Vector transaction whose reviewed form and owner signature are the owner's approval.
/// `verify` is its one constructor, so a key that the page generated signs only such a transaction.
export class ApprovedRelayTransaction {
  readonly #message: Uint8Array<ArrayBuffer>;
  readonly feePayer: string;
  readonly commitment: string;
  readonly coSigners: readonly string[];
  /// The signature buffer that holds the owner's signature, or `null` when `Verify` holds it.
  readonly signatureBuffer: string | null;

  private constructor(message: Uint8Array<ArrayBuffer>, relay: VectorRelay) {
    this.#message = message;
    this.feePayer = relay.feePayer;
    this.commitment = relay.commitment;
    this.coSigners = Object.freeze([...relay.coSigners]);
    this.signatureBuffer = relay.signatureBuffer;
    Object.freeze(this);
  }

  message(): Uint8Array<ArrayBuffer> {
    return this.#message.slice();
  }

  /// Refuses `message` unless its reviewed form has the commitment of `approval` and the owner's
  /// signature of `approval` is where its Verify reads it: inline, or in the signature buffer that
  /// the commitment names. The wallet of `approval` on chain gives the scheme.
  static async verify(
    module: WasmModule,
    message: Uint8Array,
    rpc: string,
    approval: VectorApproval
  ): Promise<ApprovedRelayTransaction> {
    const bytes = Uint8Array.from(message);
    const relay = await inspect(module, bytes, rpc, approval);

    if (relay.commitment !== approval.commitment)
      throw new VerifyError("vectorRelay", "the transaction differs from the reviewed transaction");

    if (relay.signature !== approval.signature)
      throw new VerifyError("vectorRelay", "the transaction holds another owner signature");

    return new ApprovedRelayTransaction(bytes, relay);
  }
}

async function inspect(
  module: WasmModule,
  bytes: Uint8Array,
  rpc: string,
  { cluster, wallet }: VectorApproval
): Promise<VectorRelay> {
  const message = btoa(String.fromCharCode(...bytes));
  const request = new TextEncoder().encode(JSON.stringify({ cluster, wallet, message }));
  const accounts = new Map<string, Account | null>();

  for (let round = 0; round < MAX_ROUNDS; round += 1) {
    const response = parseVectorRelay(
      module.call(encodeInput(request, accounts, []), "vectorRelay")
    );
    if ("relay" in response) return response.relay;

    const fetched = await getMultipleAccounts(rpc, response.fetch).catch((error: unknown) => {
      throw new VerifyError(
        "vectorRelay",
        `the accounts of the transaction could not be read: ${String(error)}`
      );
    });
    for (const [index, address] of response.fetch.entries()) {
      accounts.set(address, fetched[index] ?? null);
    }
  }

  throw new VerifyError("vectorRelay", "the transaction needs more account reads");
}
