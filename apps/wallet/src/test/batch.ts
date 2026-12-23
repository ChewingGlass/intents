import type { MultisigAccount } from "@/data";
import type { BatchProposal, BatchTransaction } from "@/model/batch";

export const MEMBER = "Vau1t11111111111111111111111111111111111111";
// biome-ignore lint/security/noSecrets: a public devnet address.
export const OPS = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";

/// An active batch of 8 transactions, without a review or a vote.
export const batchProposal = (
  change: Partial<BatchProposal> = {},
  progress: Partial<BatchProposal["batch"]> = {}
): BatchProposal => ({
  index: "7",
  transaction: OPS,
  status: "active",
  description: "a batch of 8 transactions",
  reading: { kind: "described", addresses: [] },
  approvals: [],
  voting: { kind: "known", rejected: [], cancelled: [], executable: change.status === "approved" },
  ...change,
  batch: { creator: MEMBER, size: 8, reviewed: 0, nextExecution: 1, ...progress },
});

export const batchMultisig = (proposals: BatchProposal[]): MultisigAccount => ({
  name: "Ops",
  address: OPS,
  vault: OPS,
  members: [MEMBER],
  voters: [MEMBER],
  executors: [MEMBER],
  threshold: 1,
  timeLockSeconds: 0,
  holdings: [],
  proposals,
  firstListedIndex: "1",
});

/// Described transactions, except for the readings of `other`.
export const batchTransactions = (
  size: number,
  other: Record<number, BatchTransaction["reading"]> = {}
): BatchTransaction[] =>
  Array.from({ length: size }, (_, at) => {
    const reading = other[at + 1];
    return {
      number: at + 1,
      reading: reading === undefined ? { kind: "described", addresses: [] } : reading,
    };
  });
