import { encodeInput } from "#/codec";
import { VerifyError } from "#/error";
import { parseBunker, parseBunkerRelay } from "#/responses";
import { getMultipleAccounts } from "#/rpc";
import type { Account, BunkerApproval, BunkerRelay, BunkerText } from "#/types";
import type { WasmModule } from "#/wasm";

const MAX_ROUNDS = 2;

export class ApprovedRelayTransaction {
  readonly #message: Uint8Array;
  readonly feePayer: string;
  readonly commitment: string;
  readonly coSigners: readonly string[];
  readonly approval: Readonly<BunkerText>;

  private constructor(message: Uint8Array, relay: BunkerRelay, approval: BunkerText) {
    this.#message = message;
    this.feePayer = relay.feePayer;
    this.commitment = relay.commitment;
    this.coSigners = Object.freeze([...relay.coSigners]);
    this.approval = Object.freeze({ owner: approval.owner, signature: approval.signature });
    Object.freeze(this);
  }

  message(): Uint8Array {
    return this.#message.slice();
  }

  static async verify(
    module: WasmModule,
    message: Uint8Array,
    rpc: string,
    approvals: readonly BunkerApproval[]
  ): Promise<ApprovedRelayTransaction | null> {
    const bytes = Uint8Array.from(message);
    const relay = await inspect(module, bytes, rpc);
    if (relay === null) return null;

    // An execute that reads a buffer holds no signature. Its commitment binds every other byte,
    // and the bunker refuses every signature but the owner's of the committed text.
    const approval = approvals.find((approved) => {
      if (relay.signature !== null && approved.signature !== relay.signature) return false;
      if (approved.commitment !== relay.commitment) return false;
      if (relay.openOwner !== null && relay.openOwner !== approved.owner) return false;

      const input = new TextEncoder().encode(JSON.stringify({ owner: approved.owner }));
      const derived = parseBunker(module.call(input, "bunker"));

      return relay.bunker === derived.bunker && relay.vault === derived.vault;
    });
    if (approval === undefined)
      throw new VerifyError(
        "bunkerRelay",
        "the relay does not run an owner authorization from this request"
      );

    return new ApprovedRelayTransaction(bytes, relay, approval);
  }
}

async function inspect(module: WasmModule, bytes: Uint8Array, rpc: string) {
  const accounts = new Map<string, Account | null>();

  for (let round = 0; round < MAX_ROUNDS; round += 1) {
    const response = parseBunkerRelay(module.call(encodeInput(bytes, accounts, []), "bunkerRelay"));
    if ("relay" in response) return response.relay;

    const fetched = await getMultipleAccounts(rpc, response.fetch);
    for (const [index, address] of response.fetch.entries()) {
      accounts.set(address, fetched[index] ?? null);
    }
  }

  throw new VerifyError("bunkerRelay", "the message's lookup tables could not be resolved");
}
