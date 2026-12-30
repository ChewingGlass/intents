// The display of an action that the service has not planned yet, such as an action that waits for
// its schedule. It fills the interface's display with the request's inputs in the form that the
// service prints them, so the page's title corrections and names apply to it as to a planned display.
// An amount in base units reads in its mint's decimals when `decimalsOf` knows them.

import type { InterfaceDefinition, InterfaceInput } from "@intents/client/service";
import type { IntentRequest } from "@intents/command/fill/prepare";
import { unitsText } from "@intents/command/model/holdings";

const REFERENCE = /\{inputs\.([A-Za-z0-9_]+)\}/g;
const ONE_REFERENCE = /^\{inputs\.([A-Za-z0-9_]+)\}$/;
const BASE_UNITS = /^\d+$/;

type DecimalsOf = (mint: string) => number | undefined;

function valueText(value: unknown): string {
  if (Array.isArray(value)) return value.map(valueText).join(", ");
  if (typeof value === "object" && value !== null && "decimal" in value)
    return String(value.decimal);

  return value === undefined || value === null ? "…" : String(value);
}

/// The mint that an amount input names: another input of the request, or a fixed address.
function amountMint(
  input: InterfaceInput | undefined,
  inputs: IntentRequest["inputs"]
): string | null {
  const amount = input?.display?.amount;
  if (amount === undefined || !("mint" in amount)) return null;

  const named = ONE_REFERENCE.exec(amount.mint);
  return named === null ? amount.mint : String(inputs[named[1] ?? ""] ?? "");
}

export function actionDisplay(
  definition: Pick<InterfaceDefinition, "display"> & Partial<Pick<InterfaceDefinition, "inputs">>,
  inputs: IntentRequest["inputs"],
  decimalsOf: DecimalsOf = () => undefined
): string {
  return definition.display.replace(REFERENCE, (_, name: string) => {
    const value = inputs[name];
    const mint = amountMint(
      definition.inputs?.find((input) => input.name === name),
      inputs
    );
    const decimals = mint === null ? undefined : decimalsOf(mint);
    if (typeof value === "string" && BASE_UNITS.test(value) && decimals !== undefined)
      return unitsText(BigInt(value), decimals);

    return valueText(value);
  });
}
