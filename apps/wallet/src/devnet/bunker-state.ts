import { base58, fromBase64 } from "@sdp/intents-client/encoding";
import { type BunkerScope, SCOPE_MODES } from "@sdp/intents-client/service";

import { BUNKER_PROGRAM } from "@/data";
import { dataView, hash, utf8 } from "@/devnet/bytes";
import { fail } from "@/devnet/errors";
import { accountInfo } from "@/devnet/rpc";
import { bunkerAddresses } from "@/devnet/verifier";

const HEADER_END = 336;
const ENTRIES_OFFSET = 340;
const ENTRY_BYTES = 128;
const EPOCH_OFFSET = 42;
const OWNER_KIND_OFFSET = 41;
/// The owner kind of an Ed25519 key, as `BunkerV2.owner_kind` records it.
export const OWNER_ED25519 = 0;
const decoder = new TextDecoder("utf-8", { fatal: true });

export interface BunkerState {
  bunker: string;
  vault: string;
  epoch: Uint8Array;
  scope: BunkerScope;
}

export async function epochNonce(epoch: Uint8Array): Promise<string> {
  return base58(await hash(Uint8Array.from([...utf8("sdp-bunker/epoch-nonce"), ...epoch])));
}

/// The epoch after the cancel or the settings change that names `nonce`. It hashes the SHA-256 of
/// the owner's signature, for every owner kind.
export async function nextEpoch(nonce: Uint8Array, signature: Uint8Array): Promise<Uint8Array> {
  return hash(Uint8Array.from([...utf8("sdp-bunker/epoch"), ...nonce, ...(await hash(signature))]));
}

function malformed(): never {
  return fail({ kind: "wallet", reason: "The bunker's account data is invalid." });
}

function parseScope(bytes: Uint8Array): BunkerScope {
  const mode = SCOPE_MODES[bytes[332] ?? -1];
  if (mode === undefined || bytes.subarray(333, HEADER_END).some((byte) => byte !== 0))
    return malformed();

  const count = dataView(bytes).getUint32(HEADER_END, true);
  if (bytes.length < ENTRIES_OFFSET + count * ENTRY_BYTES) return malformed();

  const entries = Array.from({ length: count }, (_, index) => {
    const start = ENTRIES_OFFSET + index * ENTRY_BYTES;
    const kind = bytes[start];
    const length = bytes[start + 33];
    if (
      kind === undefined ||
      kind < 1 ||
      kind > 3 ||
      length === undefined ||
      length < 1 ||
      length > 94
    )
      return malformed();

    return { kind, name: decoder.decode(bytes.subarray(start + 34, start + 34 + length)) };
  });

  return { mode, entries };
}

export async function readBunkerState(
  owner: string,
  minContextSlot?: number
): Promise<BunkerState> {
  const identity = await bunkerAddresses(owner);
  const context =
    minContextSlot === undefined
      ? undefined
      : ({ commitment: "finalized", minContextSlot } as const);
  const account = await accountInfo(identity.bunker, context);
  if (account?.owner !== BUNKER_PROGRAM || account.data[1] !== "base64") return malformed();

  const bytes = fromBase64(account.data[0]);
  const discriminator = (await hash(utf8("account:BunkerV2"))).subarray(0, 8);
  if (
    bytes.length < ENTRIES_OFFSET ||
    !discriminator.every((byte, index) => bytes[index] === byte) ||
    base58(bytes.subarray(8, 40)) !== owner ||
    bytes[40] !== 2 ||
    bytes[OWNER_KIND_OFFSET] !== OWNER_ED25519
  )
    return malformed();

  const epoch = bytes.subarray(EPOCH_OFFSET, EPOCH_OFFSET + 32);
  return { ...identity, epoch, scope: parseScope(bytes) };
}
