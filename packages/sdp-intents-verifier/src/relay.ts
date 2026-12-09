import { encodeInput } from "#/codec";
import { VerifyError } from "#/error";
import { parseBunkerRelay } from "#/responses";
import { getMultipleAccounts } from "#/rpc";
import type { Account, BunkerApproval, BunkerRelay, BunkerText } from "#/types";
import type { WasmModule } from "#/wasm";

const MAX_ROUNDS = 2;

export class ApprovedRelayTransaction {
  readonly #message: Uint8Array;
  readonly kind: BunkerRelay["kind"];
  readonly feePayer: string;
  /// The reviewed execute's commitment, or `null` for a lone open.
  readonly commitment: string | null;
  readonly coSigners: readonly string[];
  readonly approval: Readonly<BunkerText>;

  private constructor(message: Uint8Array, relay: BunkerRelay, approval: BunkerText) {
    this.#message = message;
    this.kind = relay.kind;
    this.feePayer = relay.feePayer;
    this.commitment = relay.kind === "execute" ? relay.commitment : null;
    this.coSigners = Object.freeze([...relay.coSigners]);
    this.approval = Object.freeze({
      owner: approval.owner,
      vault: approval.vault,
      signature: approval.signature,
    });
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

    const approval = approvals.find((approved) => approves(relay, approved));
    if (approval === undefined)
      throw new VerifyError(
        "bunkerRelay",
        "the relay does not run an owner authorization from this request"
      );

    return new ApprovedRelayTransaction(bytes, relay, approval);
  }
}

/// Whether `approved` is the owner's approval of `relay`. An execute that reads a buffer holds no
/// signature. Its commitment binds every other byte, and the bunker refuses every signature but the
/// owner's of the committed text. The module refuses a vault that its bunker and index do not
/// derive, and an open of another bunker. A lone open is the canonical open of its create key, so
/// its owner, vault and signature leave no other byte to choose but the blockhash.
function approves(relay: BunkerRelay, approved: BunkerApproval): boolean {
  if (relay.vault !== approved.vault) return false;

  switch (relay.kind) {
    case "open":
      return (
        approved.commitment === null &&
        relay.openOwner === approved.owner &&
        relay.signature === approved.signature
      );
    case "execute":
      if (relay.signature !== null && approved.signature !== relay.signature) return false;
      if (relay.openOwner !== null && relay.openOwner !== approved.owner) return false;

      return approved.commitment === relay.commitment;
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
