// What a stored vault transaction does: the display of the intent that its first check holds, such as
// "Send 1 SOL to bob", or its interface's name when the display does not render (`DESIGN.md`,
// 4.7.1). A vote's own text renders the whole intent. A transaction never changes after the multisig
// stores it, so the page keeps each answer it reads.

import { service } from "@/devnet/config";
import { DevnetError } from "@/devnet/errors";
import { serviceCall } from "@/devnet/service-call";
import { words } from "@/model/inputs";

const OUTSIDE_REGISTRY = "a transaction proposed outside the registry";

const descriptions = new Map<string, string>();

/// "chewing.glass/token.transfer@1.0.0" as "token transfer".
function interfaceWords(reference: string): string {
  const name = (reference.split("/")[1] ?? reference).split("@")[0] ?? "";
  return name.split(".").map(words).join(" ");
}

async function described(multisig: string, index: bigint): Promise<string> {
  try {
    const stored = await serviceCall(() => service.storedIntent(multisig, index));
    return stored.display ?? interfaceWords(stored.interface);
  } catch (error) {
    const unchecked =
      error instanceof DevnetError &&
      error.failure.kind === "service" &&
      error.failure.code === "needsWitness";
    if (unchecked) return OUTSIDE_REGISTRY;

    throw error;
  }
}

/// `transaction` is the stored transaction's address, which keys the kept answers.
export async function storedDescription(
  multisig: string,
  index: bigint,
  transaction: string
): Promise<string> {
  const kept = descriptions.get(transaction);
  if (kept !== undefined) return kept;

  const description = await described(multisig, index);
  descriptions.set(transaction, description);
  return description;
}
