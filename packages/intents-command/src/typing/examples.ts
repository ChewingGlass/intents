// The generated walks: one for each example of the tree's interfaces (`examples` in
// `definitions`). Each types the command that the display gives, with the example's values,
// and holds it to every verdict of a recorded walk. Then the command must read as the example's
// action, each value must land in its own slot, and each amount must reach the intent.

import type { CommandContext } from "#/context";
import type { CommandService } from "#/fill/service";
import { type Action, actionsIn, slotsOf } from "#/model/actions";
import { isAddress } from "#/model/addresses";
import { durationIn, durationUnit } from "#/model/durations";
import type { OptionStep, SlotStep } from "#/model/grammar";
import { roleOf } from "#/model/inputs";
import { parse } from "#/parse";
import { wordsOf } from "#/words";
import { exampleWorld, type Names } from "./example-world";
import { stubService } from "./stub";
import { commandServiceOf } from "./tape";
import type { DefinitionsTree, Example, ExampleValue } from "./tree";
import type { Keystroke, Walked } from "./walk";
import type { World } from "./world";

export interface ExampleRun {
  /// `<interface id> #<index>`, as the test names it.
  name: string;
  interfaceId: string;
  example: Example;
  context: CommandContext;
  names: Names;
  service: CommandService;
  feePayer: string;
  /// The command, or why the display gives none.
  command: string | { problem: string };
  /// The inputs that the command states, which the parse must read back.
  typed: string[];
}

/// A text value with a space goes in quotes, also as one value of a list.
function typedValue(value: ExampleValue, slot: SlotStep): string {
  const one = (text: string) =>
    slot.type.kind === "string" && /\s/.test(text) ? `"${text}"` : text;

  return Array.isArray(value) ? value.map(one).join(", ") : one(value);
}

/// The options that the person types: an optional input and a bound. A lookup's read fills its
/// input, so the person leaves it out.
function typedOptions(action: Action, example: Example): OptionStep[] {
  return action.phrase.options.filter((option) => {
    const input = action.definition.inputs.find((one) => one.name === option.slot.key);
    const role = input === undefined ? null : roleOf(input).kind;
    return option.slot.key in example.inputs && (option.required === true || role === "option");
  });
}

interface Command {
  text: string;
  typed: string[];
}

/// The template's words with the example's values, then each typed option by its words. An optional
/// template slot that the example leaves out takes its filler words with it, and the words after it.
function commandOf(action: Action, example: Example): Command {
  const words: string[] = [action.phrase.verb];
  const typed: string[] = [];
  let fillers: string[] = [];

  for (const step of action.phrase.steps) {
    if (step.kind === "word") {
      fillers.push(step.words[0] ?? "");
      continue;
    }

    const value = example.inputs[step.key];
    if (value !== undefined) {
      words.push(...fillers, typedValue(value, step));
      typed.push(step.key);
    }
    fillers = [];
  }

  const lastSlot = action.phrase.steps.filter((step) => step.kind === "slot").at(-1);
  if (lastSlot?.kind === "slot" && example.inputs[lastSlot.key] !== undefined)
    words.push(...fillers);

  for (const option of typedOptions(action, example)) {
    const value = example.inputs[option.slot.key];
    if (value === undefined) continue;

    words.push(...option.words, typedValue(value, option.slot));
    typed.push(option.slot.key);
  }

  return { text: words.join(" "), typed };
}

export function exampleRuns(tree: DefinitionsTree, world: World): ExampleRun[] {
  return [...tree.interfaces.values()].flatMap((entry) =>
    entry.examples.map((example, index): ExampleRun => {
      const { context, names } = exampleWorld(world, tree, entry.definition, example);
      const source = { tree, definition: entry.definition, example, names };
      const scope = context.scope.kind;
      const action = actionsIn(context.offered, scope).find(
        (one) => one.id === entry.definition.id
      );
      const command =
        action === undefined
          ? { problem: "the display gives no command" }
          : commandOf(action, example);

      return {
        name: `${entry.definition.id} #${index}`,
        interfaceId: entry.definition.id,
        example,
        context,
        names,
        service: commandServiceOf(stubService(source)),
        feePayer: context.wallet.vault,
        command: "text" in command ? command.text : command,
        typed: "typed" in command ? command.typed : [],
      };
    })
  );
}

const normal = (text: string) => text.toLowerCase().replace(/,\s*/g, ",").replace(/^"|"$/g, "");

/// Why the walk's command does not hold the example, or nothing.
export function misread(run: ExampleRun, walked: Walked): string[] {
  const parsed = parse(wordsOf(walked.text), run.context);
  if (parsed.action?.id !== run.interfaceId)
    return [`the command reads as ${parsed.action?.id ?? "no action"}`];

  const values = run.typed.flatMap((key) => {
    if (parsed.nested?.key === key)
      return parsed.nested.parsed.action === null ? [`the ${key} command reads as no action`] : [];

    const wanted = run.example.inputs[key];
    const held = parsed.values[key] ?? "";
    const text = Array.isArray(wanted) ? wanted.join(", ") : (wanted ?? "");
    const unit = durationUnit(
      (parsed.action === null ? [] : slotsOf(parsed.action)).find((step) => step.key === key)?.type
        .labelKind ?? null
    );
    const same =
      normal(held) === normal(text) ||
      (unit !== null && durationIn(held, unit) === durationIn(text, unit)) ||
      (run.names.address(held) ?? held) === (run.names.address(text) ?? text);
    return same ? [] : [`the ${key} slot holds "${held}", not "${text}"`];
  });

  const intent = walked.preview.kind === "ready" ? walked.preview.intent : null;
  const inputs =
    typeof intent === "object" && intent !== null && "inputs" in intent ? intent.inputs : {};
  const amounts = parsed.action.definition.inputs.flatMap((input) => {
    const wanted = run.example.inputs[input.name];
    const sent: unknown =
      typeof inputs === "object" && inputs !== null ? Reflect.get(inputs, input.name) : null;
    const decimal =
      typeof sent === "object" && sent !== null && "decimal" in sent ? String(sent.decimal) : null;
    if (input.display?.amount === undefined || typeof wanted !== "string" || decimal === null)
      return [];

    return Number(decimal) === Number(wanted)
      ? []
      : [`the intent's ${input.name} is ${decimal}, not ${wanted}`];
  });

  return [...values, ...amounts];
}

/// The keys of a command: each word typed, and each address pasted, with a rest after every word.
export function keystrokesOf(command: string): Keystroke[] {
  return command
    .split(" ")
    .flatMap((word): Keystroke[] =>
      isAddress(word) ? [{ paste: word }, { type: " " }] : [{ type: `${word} ` }]
    );
}
