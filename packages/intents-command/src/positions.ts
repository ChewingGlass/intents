// The held tokens that are positions themselves, such as a liquidity position's mint. A position
// read takes one input, a mint of a label kind, and names the held token in an output of label kind
// `position`. It applies to a mint when its `applies` checks pass with that mint as its input, and
// the service decides that for every probe of one task in one `POST /v1/reads`.

import {
  amountMintOf,
  type InterfaceDefinition,
  type InterfaceOutput,
  ServiceError,
} from "@sdp/intents-client/service";
import { z } from "zod";

import { caretRange } from "#/model/actions";
import { capitalized, words } from "#/model/inputs";
import type { Offered } from "#/model/offered";
import type { HeldPosition } from "#/model/wallet";
import type { CommandService } from "./fill/service";

/// The label kind of the output that names the held token of a position.
const POSITION_KIND = "position";
/// The service's code for a read that no approved implementation applies to.
const NO_IMPLEMENTATION = "noImplementation";

export interface PositionRead {
  definition: InterfaceDefinition;
  /// The name of the read's one input, which takes the held mint.
  input: string;
  labelKind: string;
}

/// One held mint to ask a read about. `implementation` is the one that applied before, if any.
export interface Probe {
  read: PositionRead;
  mint: string;
  implementation?: string;
}

/// What a probe found: a position with the read's outputs and the caret range of the implementation
/// that applies, a mint that the read does not apply to, or a read that failed, which says nothing
/// about the mint.
export type Probed =
  | { kind: "position"; implementation: string; outputs: Record<string, unknown> }
  | { kind: "none" }
  | { kind: "failed" };

/// The offered reads whose one input takes a mint of a label kind and that name the held token.
export function positionReads(offered: Offered): PositionRead[] {
  return [...offered.definitions.values()].flatMap((definition): PositionRead[] => {
    const [input, ...others] = definition.inputs;
    const namesToken = definition.outputs.some((output) => output.labelKind === POSITION_KIND);
    const offeredRead =
      definition.read === true && (offered.implementations.get(definition.id) ?? []).length > 0;
    if (!offeredRead || !namesToken || input?.type !== "mint" || others.length > 0) return [];

    const labelKind = input.labelKind;
    return labelKind === undefined ? [] : [{ definition, input: input.name, labelKind }];
  });
}

/// Each probe's answer, in order. The caller starts them in one task, so they go in one batch.
export function probePositions(
  probes: Probe[],
  service: Pick<CommandService, "read">
): Promise<Probed[]> {
  return Promise.all(probes.map((probe) => probeOne(probe, service)));
}

async function probeOne(probe: Probe, service: Pick<CommandService, "read">): Promise<Probed> {
  const { definition, input } = probe.read;
  const read = {
    interface: caretRange(definition.id, definition.version),
    inputs: { [input]: probe.mint },
    ...(probe.implementation === undefined ? {} : { implementation: probe.implementation }),
  };

  try {
    const answer = await service.read(read);
    const [id = "", version = ""] = answer.implementation.split("@");
    return { kind: "position", implementation: caretRange(id, version), outputs: answer.outputs };
  } catch (error) {
    return error instanceof ServiceError && error.code === NO_IMPLEMENTATION
      ? { kind: "none" }
      : { kind: "failed" };
  }
}

const AmountOutput = z.object({ uiAmountString: z.string() });

/// "liquidity.position" as "Liquidity position".
function kindName(labelKind: string): string {
  return capitalized(words(labelKind.replaceAll(".", " ")).trim());
}

/// An output as words, such as "Lower price 60 USDC" or "In range yes". An output without an amount
/// display or a flag, such as a mint, says nothing.
function fact(
  output: InterfaceOutput,
  outputs: Record<string, unknown>,
  symbolOf: (mint: string) => string
): string[] {
  const name = capitalized(words(output.name));
  const value = outputs[output.name];
  if (typeof value === "boolean") return [`${name} ${value ? "yes" : "no"}`];

  const amount = AmountOutput.safeParse(value);
  const mintOutput = /^\{outputs\.(\w+)\}$/.exec(amountMintOf(output.display?.amount) ?? "")?.[1];
  const mint = mintOutput === undefined ? undefined : outputs[mintOutput];
  if (!amount.success || typeof mint !== "string") return [];

  return [`${name} ${amount.data.uiAmountString} ${symbolOf(mint)}`];
}

/// A held position as the page lists it: the read's kind, and each output that says something.
export function heldPosition(
  read: PositionRead,
  mint: string,
  outputs: Record<string, unknown>,
  symbolOf: (mint: string) => string
): HeldPosition {
  const facts = read.definition.outputs.flatMap((output) => fact(output, outputs, symbolOf));

  return {
    mint,
    labelKind: read.labelKind,
    label: kindName(read.labelKind),
    detail: facts.join(" · "),
  };
}
