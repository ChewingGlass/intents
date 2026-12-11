import { base58, fromBase64 } from "@sdp/intents-client/encoding";
import { type BunkerScope, SCOPE_MODES } from "@sdp/intents-client/service";

import { BUNKER_PROGRAM } from "@/data";
import {
  BUNKER_EPOCH_OFFSET,
  BUNKER_HEADER_END,
  BUNKER_MAXIMUM_AGE_OFFSET,
  BUNKER_OWNER_KIND_OFFSET,
  BUNKER_OWNER_OFFSET,
  BUNKER_OWNER_PROPOSAL_OFFSET,
  BUNKER_RESERVED_OFFSET,
  BUNKER_SCOPE_ENTRIES_OFFSET,
  BUNKER_SCOPE_MODE_OFFSET,
  BUNKER_VERSION_OFFSET,
  SCOPE_ENTRY_BYTES,
} from "@/devnet/bunker-layout";
import { dataView, hash, utf8 } from "@/devnet/bytes";
import { fail } from "@/devnet/errors";
import { type OwnerKind, ownerKind } from "@/devnet/owner";
import { accountInfo } from "@/devnet/rpc";

const BUNKER_VERSION = 1;
/// The bounds of `MessageAge` (`sdp-intents-bunker-text`), in seconds.
const SHORTEST_MAXIMUM_AGE = 120;
const LONGEST_MAXIMUM_AGE = 30 * 24 * 60 * 60;
/// The owner kind of an Ed25519 key, as `BunkerV1.owner_kind` records it.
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
  const mode = SCOPE_MODES[bytes[BUNKER_SCOPE_MODE_OFFSET] ?? -1];
  const maximumAge = dataView(bytes).getUint32(BUNKER_MAXIMUM_AGE_OFFSET, true);
  if (mode === undefined || maximumAge < SHORTEST_MAXIMUM_AGE || maximumAge > LONGEST_MAXIMUM_AGE)
    return malformed();

  const count = dataView(bytes).getUint32(BUNKER_HEADER_END, true);
  if (bytes.length !== BUNKER_SCOPE_ENTRIES_OFFSET + count * SCOPE_ENTRY_BYTES) return malformed();

  const entries = Array.from({ length: count }, (_, index) => {
    const start = BUNKER_SCOPE_ENTRIES_OFFSET + index * SCOPE_ENTRY_BYTES;
    const kind = bytes[start];
    const length = bytes[start + 33];
    if (
      kind === undefined ||
      kind < 1 ||
      kind > 4 ||
      length === undefined ||
      length < 1 ||
      length > 94
    )
      return malformed();

    return { kind, name: decoder.decode(bytes.subarray(start + 34, start + 34 + length)) };
  });

  return { mode, entries };
}

/// Whether `bytes` start with the discriminator of `BunkerV1`.
export async function hasBunkerDiscriminator(bytes: Uint8Array): Promise<boolean> {
  const discriminator = (await hash(utf8("account:BunkerV1"))).subarray(0, 8);

  return discriminator.every((byte, index) => bytes[index] === byte);
}

/// The owner of a bunker and what an owner change reads: the epoch, and the commitment of the
/// pending proposal, zero bytes for none.
export interface OwnerRotationState {
  owner: string;
  ownerKind: OwnerKind;
  epoch: Uint8Array;
  ownerProposal: Uint8Array;
}

/// The bytes of the bunker's account, once its program, discriminator, version and owner kind are
/// the ones that the page reads.
async function bunkerBytes(bunker: string, minContextSlot?: number): Promise<Uint8Array> {
  const context =
    minContextSlot === undefined
      ? undefined
      : ({ commitment: "finalized", minContextSlot } as const);
  const account = await accountInfo(bunker, context);
  if (account?.owner !== BUNKER_PROGRAM || account.data[1] !== "base64") return malformed();

  const bytes = fromBase64(account.data[0]);
  if (
    bytes.length < BUNKER_SCOPE_ENTRIES_OFFSET ||
    !(await hasBunkerDiscriminator(bytes)) ||
    bytes[BUNKER_VERSION_OFFSET] !== BUNKER_VERSION ||
    ownerKind(bytes[BUNKER_OWNER_KIND_OFFSET]) === null ||
    bytes.subarray(BUNKER_RESERVED_OFFSET, BUNKER_HEADER_END).some((byte) => byte !== 0)
  )
    return malformed();

  return bytes;
}

/// The owner, the epoch and the pending owner proposal of `bunker`, whoever owns it.
export async function readOwnerRotation(bunker: string): Promise<OwnerRotationState> {
  const bytes = await bunkerBytes(bunker);
  const kind = ownerKind(bytes[BUNKER_OWNER_KIND_OFFSET]) ?? malformed();

  return {
    owner: base58(bytes.subarray(BUNKER_OWNER_OFFSET, BUNKER_OWNER_OFFSET + 32)),
    ownerKind: kind,
    epoch: bytes.slice(BUNKER_EPOCH_OFFSET, BUNKER_EPOCH_OFFSET + 32),
    ownerProposal: bytes.slice(BUNKER_OWNER_PROPOSAL_OFFSET, BUNKER_OWNER_PROPOSAL_OFFSET + 32),
  };
}

/// The state of the bunker at `identity`, whose owner must be `owner`.
export async function readBunkerState(
  identity: { bunker: string; vault: string },
  owner: string,
  minContextSlot?: number
): Promise<BunkerState> {
  const bytes = await bunkerBytes(identity.bunker, minContextSlot);
  if (base58(bytes.subarray(BUNKER_OWNER_OFFSET, BUNKER_OWNER_OFFSET + 32)) !== owner)
    return malformed();

  const epoch = bytes.subarray(BUNKER_EPOCH_OFFSET, BUNKER_EPOCH_OFFSET + 32);

  return { bunker: identity.bunker, vault: identity.vault, epoch, scope: parseScope(bytes) };
}
