// The open batches of a Squads multisig. `multisig.proposals` lists a batch without its size and its
// progress, so the page reads each one by its accounts. The rules for an open proposal are the rules
// of `read_proposals_v2`, and the `multisig.batch` read says how far the member's review is.

import { base58, fromBase58, fromBase64 } from "@intents/client/encoding";
import type { Offered } from "@intents/command/model/offered";
import { z } from "zod";

import type { BatchProgress, Proposal } from "@/data";
import { dataView, hash, u64le, utf8 } from "@/devnet/bytes";
import { chainOrWallNowMs } from "@/devnet/chain-clock";
import { describeUnknown, fail } from "@/devnet/errors";
import { offeredRead, readAny } from "@/devnet/reads";
import { multipleAccounts, type RawAccount } from "@/devnet/rpc";
import { programAddress } from "@/devnet/verifier";

// biome-ignore lint/security/noSecrets: This is a public program address.
export const SQUADS_V4 = "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf";

/// `PROPOSAL_WINDOW` of `read_proposals_v2`.
const PROPOSAL_WINDOW = 20n;

/// The fields of the multisig account that decide which proposals are open.
export interface SquadsSettings {
  timeLockSeconds: number;
  transactionIndex: bigint;
  staleTransactionIndex: bigint;
}

export interface BatchReader {
  multisig: string;
  /** The member whose review the reader reports. */
  member: string;
  offered: Offered | null;
}

const ADDRESS_BYTES = 32;
const DISCRIMINATOR_BYTES = 8;

/// The data of an account that Squads owns and that starts with the discriminator of `name`.
export async function squadsData(
  account: RawAccount | null | undefined,
  name: "Multisig" | "Batch" | "Proposal"
): Promise<Uint8Array | null> {
  if (account?.owner !== SQUADS_V4 || account.data[1] !== "base64") return null;

  const bytes = fromBase64(account.data[0]);
  const discriminator = (await hash(utf8(`account:${name}`))).subarray(0, DISCRIMINATOR_BYTES);

  return discriminator.every((byte, at) => byte === bytes[at]) ? bytes : null;
}

const MULTISIG_TIME_LOCK = 74;
const MULTISIG_TRANSACTION_INDEX = 78;
const MULTISIG_STALE_INDEX = 86;

export function squadsSettings(multisig: Uint8Array): SquadsSettings {
  const view = dataView(multisig);

  return {
    timeLockSeconds: view.getUint32(MULTISIG_TIME_LOCK, true),
    transactionIndex: view.getBigUint64(MULTISIG_TRANSACTION_INDEX, true),
    staleTransactionIndex: view.getBigUint64(MULTISIG_STALE_INDEX, true),
  };
}

const BATCH_CREATOR = 40;
const BATCH_SIZE = 83;
const BATCH_EXECUTED = 87;

type StoredBatch = Pick<BatchProgress, "creator" | "size" | "nextExecution">;

function storedBatch(batch: Uint8Array): StoredBatch {
  const view = dataView(batch);
  const size = view.getUint32(BATCH_SIZE, true);
  const executed = view.getUint32(BATCH_EXECUTED, true);

  return {
    creator: base58(batch.subarray(BATCH_CREATOR, BATCH_CREATOR + ADDRESS_BYTES)),
    size,
    nextExecution: executed < size ? executed + 1 : null,
  };
}

const PROPOSAL_STATUS = 48;
const PROPOSAL_STATUS_TIME = 49;
/// The status time and the bump precede the votes. The status `executing` has no time and is never
/// open.
const PROPOSAL_VOTES = 58;
const COUNT_BYTES = 4;

/// A draft takes transactions from its creator, and no votes.
type OpenStatus = "draft" | "active" | "approved";

const OPEN_STATUS: ReadonlyMap<number, OpenStatus> = new Map([
  [0, "draft"],
  [1, "active"],
  [3, "approved"],
]);

interface ProposalVotes {
  status: OpenStatus;
  statusSince: bigint;
  approved: string[];
  rejected: string[];
  cancelled: string[];
}

function addressList(bytes: Uint8Array, start: number): string[] {
  const length = dataView(bytes).getUint32(start, true);
  const end = start + COUNT_BYTES + length * ADDRESS_BYTES;
  if (end > bytes.length)
    return fail({ kind: "notOnDevnet", reason: "a Squads proposal ends inside its votes" });

  return Array.from({ length }, (_, at) => {
    const from = start + COUNT_BYTES + at * ADDRESS_BYTES;
    return base58(bytes.subarray(from, from + ADDRESS_BYTES));
  });
}

const listBytes = (addresses: readonly string[]) => COUNT_BYTES + addresses.length * ADDRESS_BYTES;

function proposalVotesOf(proposal: Uint8Array): ProposalVotes | null {
  const view = dataView(proposal);
  const status = OPEN_STATUS.get(view.getUint8(PROPOSAL_STATUS));
  if (status === undefined) return null;

  const approved = addressList(proposal, PROPOSAL_VOTES);
  const rejectedAt = PROPOSAL_VOTES + listBytes(approved);
  const rejected = addressList(proposal, rejectedAt);

  return {
    status,
    statusSince: view.getBigInt64(PROPOSAL_STATUS_TIME, true),
    approved,
    rejected,
    cancelled: addressList(proposal, rejectedAt + listBytes(rejected)),
  };
}

/// Squads still executes an approved batch that a later change of the multisig made stale.
const isOpen = (index: bigint, status: OpenStatus, settings: SquadsSettings) =>
  status === "approved" || index > settings.staleTransactionIndex;

const NextReview = z.object({ nextReview: z.string().regex(/^[1-9]\d{0,9}$/) });

type ReviewReading = Pick<BatchProgress, "reviewed"> & Pick<Proposal, "reading">;

/// A review that does not read changes only its own batch.
async function reviewReading(reader: BatchReader, index: bigint): Promise<ReviewReading> {
  const { multisig, member, offered } = reader;
  try {
    const read =
      offeredRead(offered, "multisig.batch") ??
      fail({ kind: "notOnDevnet", reason: "the registry offers no read of a batch" });
    const outputs = await readAny(read, { member, multisig, transactionIndex: String(index) });
    const { nextReview } = NextReview.parse(outputs);

    return { reviewed: Number(nextReview) - 1, reading: { kind: "described", addresses: [] } };
  } catch (error) {
    return { reviewed: null, reading: { kind: "unread", reason: describeUnknown(error) } };
  }
}

interface FoundBatch {
  index: bigint;
  address: string;
  stored: StoredBatch;
}

const transactionAddress = (multisig: string, index: bigint, tail: Uint8Array[] = []) =>
  programAddress(SQUADS_V4, [
    utf8("multisig"),
    fromBase58(multisig),
    utf8("transaction"),
    u64le(index),
    ...tail,
  ]);

/// The batches among the newest transactions of the multisig.
async function newestBatches(multisig: string, newest: bigint): Promise<FoundBatch[]> {
  const length = Number(newest < PROPOSAL_WINDOW ? newest : PROPOSAL_WINDOW);
  if (length === 0) return [];

  const indexes = Array.from({ length }, (_, back) => newest - BigInt(back));
  const addresses = await Promise.all(indexes.map((index) => transactionAddress(multisig, index)));
  const accounts = await multipleAccounts(addresses);
  const found = await Promise.all(
    indexes.map(async (index, at): Promise<FoundBatch[]> => {
      const data = await squadsData(accounts[at], "Batch");
      const address = addresses[at];

      return data === null || address === undefined
        ? []
        : [{ index, address, stored: storedBatch(data) }];
    })
  );

  return found.flat();
}

const batchWords = (size: number) =>
  `a batch of ${size} ${size === 1 ? "transaction" : "transactions"}`;

async function openBatch(
  reader: BatchReader,
  settings: SquadsSettings,
  batch: FoundBatch,
  account: RawAccount | null | undefined
): Promise<Proposal[]> {
  const data = await squadsData(account, "Proposal");
  const votes = data === null ? null : proposalVotesOf(data);
  if (votes === null || !isOpen(batch.index, votes.status, settings)) return [];

  const { reviewed, reading } = await reviewReading(reader, batch.index);
  const unlocksAt = votes.statusSince + BigInt(settings.timeLockSeconds);
  const now = BigInt(Math.floor(chainOrWallNowMs() / 1000));

  return [
    {
      index: String(batch.index),
      transaction: batch.address,
      status: votes.status,
      description: batchWords(batch.stored.size),
      reading,
      approvals: votes.approved,
      voting: {
        kind: "known",
        rejected: votes.rejected,
        cancelled: votes.cancelled,
        executable: votes.status === "approved" && now >= unlocksAt,
      },
      batch: { ...batch.stored, reviewed },
    },
  ];
}

export async function openBatches(
  reader: BatchReader,
  settings: SquadsSettings
): Promise<Proposal[]> {
  const batches = await newestBatches(reader.multisig, settings.transactionIndex);
  if (batches.length === 0) return [];

  const proposals = await multipleAccounts(
    await Promise.all(
      batches.map(({ index }) => transactionAddress(reader.multisig, index, [utf8("proposal")]))
    )
  );
  const open = await Promise.all(
    batches.map((batch, at) => openBatch(reader, settings, batch, proposals[at]))
  );

  return open.flat();
}
