// What a stored vault transaction does: the display of the intent that the offered
// `multisig.storedIntent` read returns, such as "Send 1 SOL to Coinbase", or its interface's name when
// the display does not render (`DESIGN.md`, 4.7.1). The read says whether the intent builds the
// stored instructions and is what the stored checks verify (spec 1.11). Only a match names the
// transaction by the intent. Otherwise the text says that the transaction only states it. A vote's
// own text renders the whole intent. A read takes no label hints, so the display prints addresses
// short, and the intent's input addresses let the page name each by the vault's book. A transaction
// never changes after the multisig stores it, so the page keeps each answer it reads. It also keeps
// a refusal of the builder, which makes the proposal stale. It does not keep a read that failed.

import { words } from "@sdp/intents-command/model/inputs";
import type { Offered } from "@sdp/intents-command/model/offered";
import { z } from "zod";

import type { Proposal } from "@/data";
import { type BuilderRefusal, DevnetError, describeUnknown } from "@/devnet/errors";
import { offeredRead, readAny } from "@/devnet/reads";
import { inputAddresses } from "@/names";

export type ProposalNaming = Pick<Proposal, "description" | "reading">;

const OUTSIDE_REGISTRY: ProposalNaming = {
  description: "a transaction proposed outside the registry",
  reading: { kind: "described", addresses: [] },
};

/// The builder's code for a transaction that holds no stored check, which no intent proposed.
const UNCHECKED = "unchecked";

const StoredIntent = z.object({
  interface: z.string(),
  display: z.string().nullable(),
  matches: z.boolean().nullable(),
  unchecked: z.string().optional(),
  inputs: z.record(z.string(), z.unknown()).optional(),
});

/// The name of a stored transaction by the intent that its check states.
function named(stored: z.infer<typeof StoredIntent>): string {
  const stated = stored.display ?? interfaceWords(stored.interface);

  switch (stored.matches) {
    case true:
      return stated;
    case false:
      return `states ${stated}, but its stored transaction or its checks differ`;
    default:
      return `states ${stated} (checked at execute)`;
  }
}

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

function failedNaming(error: unknown): ProposalNaming {
  const refusal = builderRefusal(error);
  if (refusal === null)
    return {
      description: "a stored transaction that did not read",
      reading: { kind: "unread", reason: describeUnknown(error) },
    };

  return refusal.code === UNCHECKED
    ? OUTSIDE_REGISTRY
    : {
        description: "a stored transaction that the builder cannot read",
        reading: { kind: "stale", reason: refusal.message },
      };
}

async function readNaming(
  multisig: string,
  index: bigint,
  offered: Offered | null
): Promise<ProposalNaming> {
  const read = offeredRead(offered, "multisig.storedIntent");
  if (read === null) return OUTSIDE_REGISTRY;

  const inputs = { multisig, transactionIndex: index.toString() };
  try {
    const outputs = await readAny(read, inputs);
    const stored = StoredIntent.parse(outputs.intent);
    return {
      description: named(stored),
      reading: { kind: "described", addresses: inputAddresses(stored.inputs ?? {}) },
    };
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
