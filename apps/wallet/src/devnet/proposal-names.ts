// What a stored vault transaction does: the display of the intent that the offered
// `multisig.storedIntent` read returns, such as "Send 1 SOL to bob", or its interface's name when
// the display does not render (`DESIGN.md`, 4.7.1). The read says whether the intent builds the
// stored instructions and is what the stored checks verify (spec 1.11). Only a match names the
// transaction by the intent. Otherwise the text says that the transaction only states it. A vote's
// own text renders the whole intent. A read takes no label hints, so the display prints addresses
// short, and the intent's input addresses let the page name each by the vault's book. A transaction
// never changes after the multisig stores it, so the page keeps each answer it reads.

import { words } from "@sdp/intents-command/model/inputs";
import type { Offered } from "@sdp/intents-command/model/offered";
import { z } from "zod";

import { DevnetError } from "@/devnet/errors";
import { offeredRead, readAny } from "@/devnet/reads";
import { inputAddresses } from "@/names";

/// What a stored transaction does in words, and the addresses that the words may print short.
export interface StoredDescription {
  text: string;
  addresses: string[];
}

const OUTSIDE_REGISTRY: StoredDescription = {
  text: "a transaction proposed outside the registry",
  addresses: [],
};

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

const descriptions = new Map<string, StoredDescription>();

/// "chewing.glass/token.transfer@1.0.0" as "token transfer".
function interfaceWords(reference: string): string {
  const name = (reference.split("/")[1] ?? reference).split("@")[0] ?? "";
  return name.split(".").map(words).join(" ");
}

/// The read refuses a transaction that holds no stored check, which no intent proposed.
function unchecked(error: unknown): boolean {
  if (!(error instanceof DevnetError) || error.failure.kind !== "service") return false;

  const { message, logs } = error.failure;
  return [message, ...logs].some((line) => line.includes("unchecked"));
}

async function described(
  multisig: string,
  index: bigint,
  offered: Offered | null
): Promise<StoredDescription> {
  const read = offeredRead(offered, "multisig.storedIntent");
  if (read === null) return OUTSIDE_REGISTRY;

  const inputs = { multisig, transactionIndex: index.toString() };
  try {
    const outputs = await readAny(read, inputs);
    const stored = StoredIntent.parse(outputs.intent);
    return { text: named(stored), addresses: inputAddresses(stored.inputs ?? {}) };
  } catch (error) {
    if (unchecked(error)) return OUTSIDE_REGISTRY;

    throw error;
  }
}

/// `transaction` is the stored transaction's address, which keys the kept answers.
export async function storedDescription(
  multisig: string,
  index: bigint,
  transaction: string,
  offered: Offered | null
): Promise<StoredDescription> {
  const kept = descriptions.get(transaction);
  if (kept !== undefined) return kept;

  const description = await described(multisig, index, offered);
  descriptions.set(transaction, description);
  return description;
}
