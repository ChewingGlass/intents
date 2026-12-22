// What each stored transaction of a batch does, named as the page names a proposal's transaction.
// The page reads each transaction on its own, so one that does not read leaves the others in place.

import { caretRange } from "@intents/command/model/actions";
import type { Offered } from "@intents/command/model/offered";

import { describeUnknown, fail } from "@/devnet/errors";
import { intentNaming, type ProposalNaming } from "@/devnet/proposal-names";
import { batchedRead, offeredRead } from "@/devnet/reads";

export interface BatchAddress {
  multisig: string;
  index: string;
}

const UNDECODED: ProposalNaming = {
  description: "a transaction that the wallet cannot decode",
  reading: { kind: "stale", reason: "it does not store one registry execute" },
};

export async function readBatchTransaction(
  batch: BatchAddress,
  number: number,
  offered: Offered | null
): Promise<ProposalNaming> {
  try {
    const { definition } =
      offeredRead(offered, "multisig.batch.part") ??
      fail({
        kind: "notOnDevnet",
        reason: "the registry offers no read of a batch's transactions",
      });
    const answer = await batchedRead({
      interface: caretRange(definition.id, definition.version),
      inputs: {
        multisig: batch.multisig,
        transactionIndex: batch.index,
        first: String(number),
        last: String(number),
      },
    });
    const intents = answer.storedIntents?.executes;
    if (intents?.length !== 1)
      return fail({ kind: "notOnDevnet", reason: "the service returned no intent to show" });

    const [intent] = intents;

    return intent === null ? UNDECODED : intentNaming(intent);
  } catch (error) {
    return {
      description: "a stored transaction that did not read",
      reading: { kind: "unread", reason: describeUnknown(error) },
    };
  }
}
