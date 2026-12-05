// What a stored vault transaction does: the display of the intent that the offered
// `multisig.storedIntent` read returns, such as "Send 1 SOL to bob", or its interface's name when
// the display does not render (`DESIGN.md`, 4.7.1). A vote's own text renders the whole intent. A
// transaction never changes after the multisig stores it, so the page keeps each answer it reads.

import { z } from "zod";

import { DevnetError } from "@/devnet/errors";
import { offeredRead, readImplementation, runRead } from "@/devnet/reads";
import { words } from "@/model/inputs";
import type { Offered } from "@/model/offered";

const OUTSIDE_REGISTRY = "a transaction proposed outside the registry";

const StoredIntent = z.object({ interface: z.string(), display: z.string().nullable() });

const descriptions = new Map<string, string>();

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
  offered: Offered | null,
  payer: string
): Promise<string> {
  const read = offeredRead(offered, "multisig.storedIntent");
  if (read === null) return OUTSIDE_REGISTRY;

  const inputs = { multisig, transactionIndex: index.toString() };
  try {
    const outputs = await runRead(read, await readImplementation(read, inputs, payer), inputs);
    const stored = StoredIntent.parse(outputs.intent);
    return stored.display ?? interfaceWords(stored.interface);
  } catch (error) {
    if (unchecked(error)) return OUTSIDE_REGISTRY;

    throw error;
  }
}

/// `transaction` is the stored transaction's address, which keys the kept answers. `payer` is any
/// address, because a read pays nothing.
export async function storedDescription(
  multisig: string,
  index: bigint,
  transaction: string,
  offered: Offered | null,
  payer: string
): Promise<string> {
  const kept = descriptions.get(transaction);
  if (kept !== undefined) return kept;

  const description = await described(multisig, index, offered, payer);
  descriptions.set(transaction, description);
  return description;
}
