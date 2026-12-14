import { encodeInput } from "#/codec";
import { VerifyError } from "#/error";
import { parseVectorRelay } from "#/responses";
import { getMultipleAccounts } from "#/rpc";
import type { Account, VectorApproval, VectorRelay } from "#/types";
import type { WasmModule } from "#/wasm";

const MAX_ROUNDS = 2;

/// A submitted Vector transaction whose reviewed form and owner signature are the owner's approval.
/// `verify` is its one constructor, so a key that the page generated signs only such a transaction.
export class ApprovedRelayTransaction {
  readonly #message: Uint8Array<ArrayBuffer>;
  readonly feePayer: string;
  readonly commitment: string;
  readonly coSigners: readonly string[];

  private constructor(message: Uint8Array<ArrayBuffer>, relay: VectorRelay) {
    this.#message = message;
    this.feePayer = relay.feePayer;
    this.commitment = relay.commitment;
    this.coSigners = Object.freeze([...relay.coSigners]);
    Object.freeze(this);
  }

  message(): Uint8Array<ArrayBuffer> {
    return this.#message.slice();
  }

  /// Refuses `message` unless its reviewed form has the commitment of `approval` and its Verify
  /// holds the owner's signature of `approval`.
  static async verify(
    module: WasmModule,
    message: Uint8Array,
    rpc: string,
    approval: VectorApproval
  ): Promise<ApprovedRelayTransaction> {
    const bytes = Uint8Array.from(message);
    const relay = await inspect(module, bytes, rpc);

    if (relay.commitment !== approval.commitment)
      throw new VerifyError("vectorRelay", "the transaction differs from the reviewed transaction");

    if (relay.signature !== approval.signature)
      throw new VerifyError("vectorRelay", "the transaction holds another owner signature");

    return new ApprovedRelayTransaction(bytes, relay);
  }
}

async function inspect(module: WasmModule, bytes: Uint8Array, rpc: string): Promise<VectorRelay> {
  const accounts = new Map<string, Account | null>();

  for (let round = 0; round < MAX_ROUNDS; round += 1) {
    const response = parseVectorRelay(module.call(encodeInput(bytes, accounts, []), "vectorRelay"));
    if ("relay" in response) return response.relay;

    const fetched = await getMultipleAccounts(rpc, response.fetch);
    for (const [index, address] of response.fetch.entries()) {
      accounts.set(address, fetched[index] ?? null);
    }
  }

  throw new VerifyError("vectorRelay", "the message's lookup tables could not be resolved");
}
