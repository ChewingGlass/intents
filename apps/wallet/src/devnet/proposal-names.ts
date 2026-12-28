// What a stored vault transaction does: the display of the intent that the offered
// `multisig.storedIntent` read returns, such as "Send 1 SOL to Coinbase", or its interface's name when
// the display does not render (`DESIGN.md`, 4.7.1). The transaction stores one `execute` of the
// intent, so the intent is all that it can do. The builder refuses a transaction of another form. A
// vote's own text renders the whole intent. A read takes no label hints, so the display prints addresses
// short, and the intent's input addresses let the page name each by the vault's book. A transaction
// never changes after the multisig stores it, so the page keeps each answer it reads. It also keeps
// a refusal of the builder, which makes the proposal stale. It does not keep a read that failed.

import { words } from "@intents/command/model/inputs";
import type { Offered } from "@intents/command/model/offered";
import { z } from "zod";

import type { Proposal } from "@/data";
import { type BuilderRefusal, DevnetError, describeUnknown } from "@/devnet/errors";
import { offeredRead, readAny } from "@/devnet/reads";
import { inputAddresses } from "@/names";

export type ProposalNaming = Pick<Proposal, "description" | "reading">;

export const OUTSIDE_REGISTRY: ProposalNaming = {
  description: "a transaction proposed outside the registry",
  reading: { kind: "unchecked" },
};

/// The builder's code for a transaction that is not one `execute`, which no intent proposed.
const UNCHECKED = "unchecked";

const StoredIntent = z.object({
  interface: z.string(),
  display: z.string().nullable(),
  inputs: z.record(z.string(), z.unknown()).optional(),
});

const kept = new Map<string, ProposalNaming>();

/// "chewing.glass/token.transfer@1.0.0" as "token transfer".
function interfaceWords(reference: string): string {
  const name = (reference.split("/")[1] ?? reference).split("@")[0] ?? "";
  return name.split(".").map(words).join(" ");
}

function builderRefusal(error: unknown): BuilderRefusal | null {
  return error instanceof DevnetError && error.failure.kind === "service"
    ? error.failure.refusal
    : null;
}

export const unreadNaming = (reason: string): ProposalNaming => ({
  description: "a stored transaction that could not be loaded",
  reading: { kind: "unread", reason },
});

function failedNaming(error: unknown): ProposalNaming {
  const refusal = builderRefusal(error);
  if (refusal === null) return unreadNaming(describeUnknown(error));

  return refusal.code === UNCHECKED
    ? OUTSIDE_REGISTRY
    : {
        description: "a stored transaction that the wallet cannot read",
        reading: { kind: "stale", reason: refusal.message },
      };
}

/// The naming of an intent as the service returns it. An intent of another form throws.
export function intentNaming(intent: unknown): ProposalNaming {
  const stored = StoredIntent.parse(intent);

  return {
    description: stored.display ?? interfaceWords(stored.interface),
    reading: { kind: "described", addresses: inputAddresses(stored.inputs ?? {}) },
  };
}

async function readNaming(
  multisig: string,
  index: bigint,
  offered: Offered | null
): Promise<ProposalNaming> {
  const read = offeredRead(offered, "multisig.storedIntent");
  if (read === null) return unreadNaming("the registry offers no read of a stored transaction");

  const inputs = { multisig, transactionIndex: index.toString() };
  try {
    const outputs = await readAny(read, inputs);

    return intentNaming(outputs.intent);
  } catch (error) {
    return failedNaming(error);
  }
}

/// `transaction` is the stored transaction's address, which keys the kept answers.
export async function storedNaming(
  multisig: string,
  index: bigint,
  transaction: string,
  offered: Offered | null
): Promise<ProposalNaming> {
  const known = kept.get(transaction);
  if (known !== undefined) return known;

  const naming = await readNaming(multisig, index, offered);
  if (naming.reading.kind !== "unread") kept.set(transaction, naming);

  return naming;
}
