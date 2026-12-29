// The labels that one bunker copies from another, in one labeling command each. The command needs
// nothing onchain but the target's own book. A command holds as many entries as its message fits.

import type { NamedRow } from "@intents/command/row-actions";

import type { LabeledAddress } from "@/data";

/// The registry returns at most this many bytes of message (`MAX_CHECKED_TEXT_LEN` in
/// `crates/core/spec/src/registry/checks.rs`). The message must fit, or the plan fails.
const MESSAGE_LIMIT_BYTES = 1_024;

/// The rest of the message: the step's heading, the clause that names the book's owner, and the
/// rent, relay and validity lines. They take about 350 bytes. The rest is a margin.
const MESSAGE_FRAME_BYTES = 448;

/// The separators of the three lists in the message: `", "` between two items of each list.
const SEPARATOR_BYTES = 6;

const ENTRIES_BYTES = MESSAGE_LIMIT_BYTES - MESSAGE_FRAME_BYTES;

const bytes = (text: string) => new TextEncoder().encode(text).length;

const entryBytes = (entry: LabeledAddress) =>
  bytes(entry.address) + bytes(entry.name) + bytes(entry.kind) + SEPARATOR_BYTES;

export interface MissingLabels {
  /// The entries that the target lacks, by address and by label.
  copyable: LabeledAddress[];
  /// The entries that the labeling command cannot write, because a comma splits its lists.
  refused: LabeledAddress[];
}

/// The entries of `source` whose address and label `target` does not hold. A label matches without
/// case, as the registry compares them.
export function missingLabels(
  source: readonly LabeledAddress[],
  target: readonly LabeledAddress[]
): MissingLabels {
  const addresses = new Set(target.map((entry) => entry.address));
  const names = new Set(target.map((entry) => entry.name.toLowerCase()));
  const missing = source.filter(
    (entry) => !addresses.has(entry.address) && !names.has(entry.name.toLowerCase())
  );

  return {
    copyable: missing.filter((entry) => !entry.name.includes(",")),
    refused: missing.filter((entry) => entry.name.includes(",")),
  };
}

export interface CopyBatch {
  /// The entries of the next command, in the order of the source.
  now: NamedRow[];
  /// How many entries wait for a later command.
  later: number;
}

/// The first entries that fit one message. The rest wait for the next copy, which starts from the
/// book after this one lands.
export function nextCopyBatch(copyable: readonly LabeledAddress[]): CopyBatch {
  const sizes = copyable.map(entryBytes);
  const usedBy = (count: number) => sizes.slice(0, count).reduce((sum, size) => sum + size, 0);
  const overflowAt = sizes.findIndex((_, at) => usedBy(at + 1) > ENTRIES_BYTES);
  const count = overflowAt === -1 ? copyable.length : overflowAt;

  return {
    now: copyable.slice(0, count).map((entry) => ({
      address: entry.address,
      name: entry.name,
      bookKind: entry.kind,
    })),
    later: copyable.length - count,
  };
}
