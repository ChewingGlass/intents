// Whether an action pays out: an `outflow` or a `closes` takes a token that an input chooses from a
// signer, no `inflow` returns value to that signer, and another address input names the recipient.
// A swap returns value, a rent payment fixes its mint, and a burn names no recipient. The
// postconditions decide, and the name of an input decides nothing.

import type { InterfaceDefinition, PostCondition } from "@intents/client/service";

/// The inputs of an action that pays out.
export interface Payout {
  sender: string;
  /// Each input that can name the recipient (`recipientInputs`). A limit on any of them counts as a
  /// limit on the recipient.
  recipients: string[];
  /// The input that bounds the outflow, or `null` for a `closes`, which moves the whole balance.
  amount: string | null;
  /// The input that names the token that leaves.
  mint: string;
}

type Document = Pick<InterfaceDefinition, "inputs" | "postConditions">;

const INPUT_REFERENCE = /^\{inputs\.(\w+)\}$/;

const inputNamed = (reference: unknown): string | null =>
  typeof reference === "string" ? (INPUT_REFERENCE.exec(reference)?.[1] ?? null) : null;

/// The fields of the one check that `condition` holds, when it holds `kind`.
function fieldsOf(condition: PostCondition, kind: string): Record<string, unknown> | null {
  const fields = condition[kind];

  return typeof fields === "object" && fields !== null ? (fields as Record<string, unknown>) : null;
}

interface Outflow {
  sender: string;
  mint: string;
  amount: string | null;
}

function outflowOf(condition: PostCondition): Outflow | null {
  const fields = fieldsOf(condition, "outflow") ?? fieldsOf(condition, "closes");
  const sender = inputNamed(fields?.from);
  const mint = inputNamed(fields?.mint);
  if (fields === null || sender === null || mint === null) return null;

  return { sender, mint, amount: inputNamed(fields.max) };
}

/// The inputs that can name the recipient of `outflow`: the owner of each `inflow` of the same mint,
/// or, without one, every address input that is neither a signer nor the sender, so that a
/// stranding is never missed. The service reads the same rule (`stranding/catalog.rs`).
function recipientInputs(definition: Document, outflow: Outflow): string[] {
  const inflows = definition.postConditions.flatMap((condition) => {
    const fields = fieldsOf(condition, "inflow");
    const to = inputNamed(fields?.to);

    return to !== null && to !== outflow.sender && inputNamed(fields?.mint) === outflow.mint
      ? [to]
      : [];
  });
  if (inflows.length > 0) return inflows;

  return definition.inputs
    .filter((input) => input.type === "address" && input.signer !== true)
    .map((input) => input.name)
    .filter((name) => name !== outflow.sender);
}

/// The payout of `definition`, or `null` when no value leaves the signer for an address that the
/// intent names.
export function payoutOf(definition: Document | null): Payout | null {
  if (definition === null) return null;

  const { inputs, postConditions } = definition;
  const signers = new Set(
    inputs.filter((input) => input.signer === true && input.type === "address").map((i) => i.name)
  );
  const mints = new Set(inputs.filter((input) => input.type === "mint").map((input) => input.name));
  const returnsTo = new Set(
    postConditions.flatMap((condition) => inputNamed(fieldsOf(condition, "inflow")?.to) ?? [])
  );
  const outflow = postConditions
    .map(outflowOf)
    .find(
      (found) =>
        found !== null &&
        signers.has(found.sender) &&
        mints.has(found.mint) &&
        !returnsTo.has(found.sender)
    );
  if (outflow == null) return null;

  const recipients = recipientInputs(definition, outflow);
  if (recipients.length === 0) return null;

  return {
    sender: outflow.sender,
    recipients,
    amount: outflow.amount,
    mint: outflow.mint,
  };
}
