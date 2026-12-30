// The display of an action that the service has not planned yet, such as an action that waits for
// its schedule. It fills the interface's display with the request's inputs in the form that the
// service prints them, so the page's title corrections and names apply to it as to a planned display.

import type { InterfaceDefinition } from "@intents/client/service";
import type { IntentRequest } from "@intents/command/fill/prepare";

const REFERENCE = /\{inputs\.([A-Za-z0-9_]+)\}/g;

function valueText(value: unknown): string {
  if (Array.isArray(value)) return value.map(valueText).join(", ");
  if (typeof value === "object" && value !== null && "decimal" in value)
    return String(value.decimal);

  return value === undefined || value === null ? "…" : String(value);
}

export const actionDisplay = (
  definition: Pick<InterfaceDefinition, "display">,
  inputs: IntentRequest["inputs"]
): string => definition.display.replace(REFERENCE, (_, name: string) => valueText(inputs[name]));
