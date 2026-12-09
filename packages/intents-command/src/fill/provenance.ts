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

/// Each address that a read input takes from an input of the action that a person picks from a
/// list, other than a mint, such as a swap's pool.
function venues(pending: PendingRead, action: Action, offered: Offered): string[] {
  return Object.entries(pending.read.inputs).flatMap(([readInput, bound]) => {
    const name = typeof bound === "string" ? referencedInput(bound) : null;
    const input = action.definition.inputs.find((entry) => entry.name === name);
    const value = pending.body.inputs[readInput];
    const kind = input?.labelKind;
    if (
      input === undefined ||
      kind === undefined ||
      kind === MINT_KIND ||
      typeof value !== "string" ||
      !isAddress(value)
    )
      return [];

    const label = labelsOfKind(offered, kind).get(value);
    return [`${words(input.name)} ${label === undefined ? value : `${label} (${short(value)})`}`];
  });
}
