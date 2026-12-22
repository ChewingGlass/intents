// The approval of a Squads batch in parts. The onchain review of the member says where the next part
// starts, so a caller that stops and returns later continues from the same transaction.

import { type BatchedRead, ServiceError } from "#/service";

/// A batch as one member votes on it. `payer` pays the fee of each part.
export interface BatchVote {
  member: string;
  multisig: string;
  transactionIndex: string;
  payer: string;
}

/// The transactions `first` to `last` of a batch of `size`. The member reviewed those before `first`.
/// A client shows that number before a part that casts the vote.
export interface BatchPart {
  first: number;
  last: number;
  size: number;
  castsVote: boolean;
}

export interface ApproveBatchPlan {
  spec: "intents@1";
  kind: "plan";
  payers: { fee: string };
  intents: { interface: string; implementation: string; inputs: Record<string, string> }[];
}

export interface PreparedPart<Prepared> {
  part: BatchPart;
  prepared: Prepared;
}

/// The service calls of a part. `prepare` plans it and does not send it.
export interface BatchService<Prepared> {
  read(read: BatchedRead): Promise<{ outputs: Record<string, unknown> }>;
  prepare(plan: ApproveBatchPlan): Promise<Prepared>;
}

/// The most token transfers that fit one part. The service refuses a part that is too large.
const MAX_PART_LENGTH = 3;

function count(outputs: Record<string, unknown>, name: string): number {
  const value = outputs[name];
  if (typeof value !== "string" || !/^[1-9]\d{0,9}$/.test(value))
    throw new Error(`The batch read returned no ${name}.`);

  return Number(value);
}

/// The parts that can come next, the longest first.
export function nextParts(outputs: Record<string, unknown>): BatchPart[] {
  const first = count(outputs, "nextReview");
  const size = count(outputs, "nextNumber") - 1;
  const length = Math.min(MAX_PART_LENGTH, size - first + 1);

  if (length < 1)
    throw new Error(
      "The batch has no transaction left to review. Close the review to read it again."
    );

  return Array.from({ length }, (_, dropped) => {
    const last = first + length - 1 - dropped;

    return { first, last, size, castsVote: last === size };
  });
}

export function approvePartPlan(vote: BatchVote, part: BatchPart): ApproveBatchPlan {
  const { payer, ...batch } = vote;

  return {
    spec: "intents@1",
    kind: "plan",
    payers: { fee: payer },
    intents: [
      {
        interface: "chewing.glass/multisig.approveBatch@^2",
        implementation: "chewing.glass/squads.v4.approveBatch@^2",
        inputs: { ...batch, first: String(part.first), last: String(part.last) },
      },
    ],
  };
}

const isTooLarge = (error: unknown) => error instanceof ServiceError && error.code === "doesNotFit";

/// Prepares the longest next part that fits. The caller lands it and calls this again until
/// `part.castsVote` landed. The review closes with the vote, so a later call starts at 1 again.
export async function prepareNextPart<Prepared>(
  service: BatchService<Prepared>,
  vote: BatchVote
): Promise<PreparedPart<Prepared>> {
  const { payer: _, ...inputs } = vote;
  const { outputs } = await service.read({
    interface: "chewing.glass/multisig.batch@^2",
    implementation: "chewing.glass/squads.v4.batch@^2",
    inputs,
  });

  for (const part of nextParts(outputs)) {
    try {
      return { part, prepared: await service.prepare(approvePartPlan(vote, part)) };
    } catch (error) {
      if (!isTooLarge(error) || part.first === part.last) throw error;
    }
  }

  throw new Error("The batch has no part to prepare.");
}
