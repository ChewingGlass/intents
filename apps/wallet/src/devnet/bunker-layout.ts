// Where `BunkerV1` (`sdp-intents-bunker-text`, `account.rs`) holds each field. An offset counts
// from the start of the account data, after its 8-byte discriminator. The page reads no other
// offset.

const DISCRIMINATOR_BYTES = 8;
const BUNKER_HEADER_LEN = 431;

export const BUNKER_OWNER_OFFSET = DISCRIMINATOR_BYTES;
export const BUNKER_VERSION_OFFSET = DISCRIMINATOR_BYTES + 32;
export const BUNKER_OWNER_KIND_OFFSET = DISCRIMINATOR_BYTES + 33;
export const BUNKER_EPOCH_OFFSET = DISCRIMINATOR_BYTES + 34;
export const BUNKER_SCOPE_MODE_OFFSET = DISCRIMINATOR_BYTES + 323;
export const BUNKER_MAXIMUM_AGE_OFFSET = DISCRIMINATOR_BYTES + 324;
export const BUNKER_CREATE_KEY_OFFSET = DISCRIMINATOR_BYTES + 328;
/// The config authority at `DISCRIMINATOR_BYTES + 360` takes any 32 bytes, so the page reads past it.
/// The commitment of the pending owner proposal, or zero bytes for none.
export const BUNKER_OWNER_PROPOSAL_OFFSET = DISCRIMINATOR_BYTES + 392;
export const BUNKER_RESERVED_OFFSET = DISCRIMINATOR_BYTES + 424;
export const BUNKER_HEADER_END = DISCRIMINATOR_BYTES + BUNKER_HEADER_LEN;

/// The scope's entry count, a `u32`, follows the header, and the entries follow the count.
export const BUNKER_SCOPE_ENTRIES_OFFSET = BUNKER_HEADER_END + 4;
export const SCOPE_ENTRY_BYTES = 128;
