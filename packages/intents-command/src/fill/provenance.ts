// Who quoted a bound: the read implementation, each venue that the read prices, and the slippage that
// it takes off. The wallet shows it beside the bound, so a person sees where a suggestion comes from.

import { type Action, implementationName } from "#/model/actions";
import { isAddress, short } from "#/model/addresses";
import { referencedInput, words } from "#/model/inputs";
import { labelsOfKind, type Offered } from "#/model/offered";
import type { PendingRead } from "./prepare";

const MINT_KIND = "mint";

/// Such as "quoted by orca whirlpools, pool Orca SOL/USDC (75cF…HwpE), 1% slippage".
export function quotedBy(pending: PendingRead, action: Action, offered: Offered): string {
  const [id = ""] = (pending.body.implementation ?? "").split("@");
  const name = id === "" ? pending.read.name : implementationName(id, pending.read.interface);
  const slippage = pending.body.inputs.slippageBps;
  const slipped =
    typeof slippage === "number" || typeof slippage === "string"
      ? [`${Number(slippage) / 100}% slippage`]
      : [];

  return [`quoted by ${name}`, ...venues(pending, action, offered), ...slipped].join(", ");
}

/// Each address that the read takes from an input that a person picks from a list, other than a
/// mint: an input of the action that the read binds, such as a swap's pool, or an implementation's
/// own input that its binding passes (spec 1.14).
function venues(pending: PendingRead, action: Action, offered: Offered): string[] {
  const bound = Object.entries(pending.read.inputs).flatMap(([readInput, value]) => {
    const name = typeof value === "string" ? referencedInput(value) : null;
    const input = action.definition.inputs.find((entry) => entry.name === name);
    return input === undefined ? [] : [{ readInput, name: input.name, kind: input.labelKind }];
  });
  const own = action.phrase.options
    .filter((option) => option.implementation === true && option.slot.key in pending.body.inputs)
    .map((option) => ({
      readInput: option.slot.key,
      name: option.slot.key,
      kind: option.slot.type.labelKind ?? undefined,
    }));

  return [...bound, ...own].flatMap(({ readInput, name, kind }) => {
    const value = pending.body.inputs[readInput];
    if (kind === undefined || kind === MINT_KIND || typeof value !== "string" || !isAddress(value))
      return [];

    const label = labelsOfKind(offered, kind).get(value);
    return [`${words(name)} ${label === undefined ? short(value) : `${label} (${short(value)})`}`];
  });
}
