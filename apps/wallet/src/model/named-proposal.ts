import type { InterfaceDefinition } from "@intents/client/service";
import { SCOPE_LABEL_KIND } from "@intents/command/model/live";

import type { MultisigAccount, Proposal } from "@/data";

/// The label kinds of the index of a proposal. A batch is a proposal too.
const PROPOSAL_LABEL_KINDS: ReadonlySet<string | undefined> = new Set(["proposal", "batch"]);

type Definition = Pick<InterfaceDefinition, "inputs">;
type Inputs = Readonly<Record<string, unknown>>;

export function namedMultisig(
  definition: Definition,
  inputs: Inputs,
  multisigs: readonly MultisigAccount[]
): MultisigAccount | null {
  const input = definition.inputs.find(({ labelKind }) => labelKind === SCOPE_LABEL_KIND);
  if (input === undefined) return null;

  return multisigs.find(({ address }) => address === inputs[input.name]) ?? null;
}

/// The open proposal whose index an input holds, such as the proposal of a vote.
export function namedProposal(
  definition: Definition,
  inputs: Inputs,
  multisig: MultisigAccount
): Proposal | null {
  const input = definition.inputs.find(({ labelKind }) => PROPOSAL_LABEL_KINDS.has(labelKind));
  if (input === undefined) return null;

  return multisig.proposals.find(({ index }) => index === String(inputs[input.name])) ?? null;
}
