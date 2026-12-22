// The signed steps of a batch. Each step is one text. An approval takes one text for each part, and
// an execution takes one text for each transaction. Each plan reads the batch again, so it continues
// from the progress that devnet holds.

import { prepareNextPart } from "@intents/client/batch-review";
import { ServiceError } from "@intents/client/service";
import type { IntentRequest } from "@intents/command/fill/prepare";

import type { BatchAddress } from "@/devnet/batch-transactions";
import { DevnetError, fail } from "@/devnet/errors";
import { type Planned, planIntents, run, signPlanned } from "@/devnet/intent";
import { serviceReads } from "@/devnet/reads";
import { serviceCall } from "@/devnet/service-call";
import type { Session } from "@/devnet/session";
import { approvalLead, type BatchAction, executionLead, rangeWords } from "@/model/batch";

export interface BatchText {
  planned: Planned;
  lead: string;
  landed: string;
  /** The last transaction that the text covers, when the same action continues after it. */
  continuesAfter: number | null;
}

/// `prepareNextPart` tries a shorter part when the service refuses one that does not fit.
async function planPart(intents: readonly IntentRequest[], session: Session): Promise<Planned> {
  const [first, ...rest] = intents;
  if (first === undefined) return fail({ kind: "wallet", reason: "The part holds no intent." });

  try {
    return await planIntents([first, ...rest], session, []);
  } catch (error) {
    if (
      error instanceof DevnetError &&
      error.failure.kind === "service" &&
      error.failure.code === "doesNotFit"
    )
      throw new ServiceError(0, error.failure.code, error.failure.message, null);

    throw error;
  }
}

async function planApproval(batch: BatchAddress, session: Session): Promise<BatchText> {
  const { part, prepared } = await serviceCall(() =>
    prepareNextPart(
      { read: serviceReads.read, prepare: (plan) => planPart(plan.intents, session) },
      {
        member: session.wallet.vault,
        multisig: batch.multisig,
        transactionIndex: batch.index,
        payer: session.owner.address,
      }
    )
  );

  return {
    planned: prepared,
    lead: approvalLead(part),
    landed: part.castsVote
      ? `Approved batch #${batch.index}`
      : `Reviewed ${rangeWords(part.first, part.last)} of batch #${batch.index}`,
    continuesAfter: part.castsVote ? null : part.last,
  };
}

/// The plan of one `multisig` interface at version 1, by its Squads v4 implementation.
function planSquads(
  name: string,
  batch: BatchAddress,
  session: Session,
  inputs: Record<string, string> = {}
): Promise<Planned> {
  return planIntents(
    [
      {
        interface: `chewing.glass/multisig.${name}@^1`,
        implementation: `chewing.glass/squads.v4.${name}@^1`,
        inputs: {
          member: session.wallet.vault,
          multisig: batch.multisig,
          transactionIndex: batch.index,
          ...inputs,
        },
      },
    ],
    session,
    []
  );
}

const COUNT = /^\d{1,10}$/;

async function planExecution(batch: BatchAddress, session: Session): Promise<BatchText> {
  const { outputs } = await serviceCall(() =>
    serviceReads.read({
      interface: "chewing.glass/multisig.batch@^2",
      implementation: "chewing.glass/squads.v4.batch@^2",
      inputs: {
        member: session.wallet.vault,
        multisig: batch.multisig,
        transactionIndex: batch.index,
      },
    })
  );
  const { nextExecution, nextNumber } = outputs;
  if (
    typeof nextExecution !== "string" ||
    typeof nextNumber !== "string" ||
    !COUNT.test(nextExecution) ||
    !COUNT.test(nextNumber)
  )
    return fail({ kind: "notOnDevnet", reason: "the batch read returned no counts" });

  const number = Number(nextExecution);
  const size = Number(nextNumber) - 1;
  if (number === 0)
    return fail({ kind: "wallet", reason: "The batch has no transaction left to execute." });

  return {
    planned: await planSquads("executeBatch", batch, session, { transactionNumber: nextExecution }),
    lead: executionLead(number, size),
    landed: `Executed transaction ${number} of batch #${batch.index}`,
    continuesAfter: number === size ? null : number,
  };
}

export async function planBatchAction(
  action: BatchAction,
  batch: BatchAddress,
  session: Session
): Promise<BatchText> {
  switch (action) {
    case "approve":
      return planApproval(batch, session);
    case "execute":
      return planExecution(batch, session);
    case "reject":
      return {
        planned: await planSquads("reject", batch, session),
        lead: "You sign this text. It casts your rejection of the whole batch.",
        landed: `Rejected batch #${batch.index}`,
        continuesAfter: null,
      };
    case "cancel":
      return {
        planned: await planSquads("cancel", batch, session),
        lead: "You sign this text. It casts your vote to cancel the whole batch.",
        landed: `Voted to cancel batch #${batch.index}`,
        continuesAfter: null,
      };
    case "closeReview":
      return {
        planned: await planSquads("closeReview", batch, session),
        lead: "You sign this text. It deletes your recorded review, so your next approval starts at transaction 1.",
        landed: `Closed the review of batch #${batch.index}`,
        continuesAfter: null,
      };
    default:
      return action satisfies never;
  }
}

/// Signs the reviewed text and runs it. Answers the signature of the landed transaction.
export async function landBatchAction(session: Session, planned: Planned): Promise<string> {
  const signature = await signPlanned(planned, session);
  const ran = await run(planned, session, signature, []);

  return ran.signatures.at(-1) ?? fail({ kind: "wallet", reason: "The relay landed no vote." });
}
