// The title of a planned text as the owner typed it. The service renders each value of a display in
// one form, so the page corrects three of them: a list of registry actions reads as the group that it
// is, or as the actions' titles, a duration reads in its largest whole unit, and the bunker's own
// scope is left out with the words that name it, as the typed command leaves it out. The signed text
// keeps its own words.

import type { InterfaceDefinition } from "@intents/client/service";
import type { IntentRequest } from "@intents/command/fill/prepare";
import { short } from "@intents/command/model/addresses";
import { durationText, durationUnit, type TimeUnit } from "@intents/command/model/durations";
import { ownScopeFills } from "@intents/command/model/grammar";
import type { NamedValue } from "@intents/command/model/named-values";
import type { Offered } from "@intents/command/model/offered";
import { withoutVersion } from "@intents/command/model/offered";

import { periodText } from "@/model/period";

/// What the title reads: the wallet's own scope and what the registry offers, with its named values.
export interface TitleWallet {
  ownScope?: string;
  offered?: Offered | null;
}

const PREPOSITIONS = /\s+(?:in|of|for|to|under|from|on)\s+\S+\s*$/;

/// The words before `{inputs.<name>}` in the display that name the input, such as " in scope ".
function namingWords(display: string, name: string): string | null {
  const [before] = display.split(`{inputs.${name}}`);
  const match = before === undefined || before === display ? null : PREPOSITIONS.exec(before);

  return match === null ? null : match[0];
}

function withoutOwnScope(
  title: string,
  definition: InterfaceDefinition,
  inputs: IntentRequest["inputs"],
  own: string
) {
  return definition.inputs
    .filter((input) => ownScopeFills(input, "wallet") && inputs[input.name] === own)
    .reduce((text, input) => {
      const words = namingWords(definition.display, input.name);
      return words === null ? text : text.replace(`${words}${short(own)}`, "");
    }, title);
}

const WHOLE_NUMBER = /^\d+$/;

/// The text of a duration that follows `before` in a display, such as "day" after "every" for one day.
const durationAfter = (before: string, value: bigint, unit: TimeUnit): string =>
  /\bevery\s$/.test(before) ? periodText(value, unit) : durationText(value, unit);

/// `title` with each duration that the display follows with its unit, such as "86400 seconds", in
/// the largest unit that holds it whole, such as "1 day".
function withDurations(
  title: string,
  definition: InterfaceDefinition,
  inputs: IntentRequest["inputs"]
) {
  return definition.inputs.reduce((text, input) => {
    const unit = durationUnit(input.labelKind ?? null);
    const value = String(inputs[input.name] ?? "");
    const [before = "", after] = definition.display.split(`{inputs.${input.name}}`);
    if (unit === null || after === undefined || !WHOLE_NUMBER.test(value)) return text;
    if (!after.startsWith(` ${unit}`)) return text;

    return text.replace(`${value} ${unit}`, durationAfter(before, BigInt(value), unit));
  }, title);
}

/// The words of a title before its first blank, such as "Send" for "Send … to …".
const shortTitle = (title: string) => title.split("…")[0]?.trim() || title;

const listText = (parts: readonly string[]) =>
  parts.length < 2 ? (parts[0] ?? "") : `${parts.slice(0, -1).join(", ")} and ${parts.at(-1)}`;

/// The items as the groups that they hold whole, then each other item by its title.
function itemsText(items: readonly string[], named: readonly NamedValue[]): string | null {
  const groups = named.filter((one) => one.value.includes(","));
  let left = [...items];
  const parts: string[] = [];
  for (const group of groups) {
    const members = group.value.split(",");
    if (members.every((member) => left.includes(member))) {
      parts.push(group.name);
      left = left.filter((item) => !members.includes(item));
    }
  }

  const titles = left.map((item) => named.find((one) => one.value === item));
  if (titles.some((one) => one === undefined)) return null;

  return listText([...parts, ...titles.map((one) => shortTitle(one?.label ?? one?.name ?? ""))]);
}

function withListTitles(
  title: string,
  definition: InterfaceDefinition,
  inputs: IntentRequest["inputs"],
  offered: Offered
) {
  return definition.inputs.reduce((text, input) => {
    const value = inputs[input.name];
    const named = input.labelKind === undefined ? [] : (offered.named?.get(input.labelKind) ?? []);
    if (!Array.isArray(value) || named.length === 0) return text;

    const items = value.filter((item): item is string => typeof item === "string");
    const shown = itemsText(items, named);
    return shown === null ? text : text.replace(items.join(", "), shown);
  }, title);
}

/// `title` with the values of `intents` in the words that the owner typed.
export function typedTitle(
  title: string,
  intents: readonly IntentRequest[],
  wallet: TitleWallet
): string {
  const offered = wallet.offered;
  if (offered === undefined || offered === null) return title;

  return intents.reduce((text, intent) => {
    const definition = offered.definitions.get(withoutVersion(intent.interface));
    if (definition === undefined) return text;

    const listed = withDurations(
      withListTitles(text, definition, intent.inputs, offered),
      definition,
      intent.inputs
    );
    return wallet.ownScope === undefined
      ? listed
      : withoutOwnScope(listed, definition, intent.inputs, wallet.ownScope);
  }, title);
}
