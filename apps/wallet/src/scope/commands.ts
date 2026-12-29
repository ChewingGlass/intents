// The commands that the scope page's sections write in the page's bar. A section names a published
// action and the values that it fills, and the engine writes the action's phrase with them, so a
// button reads as the registry's current display. A request may name a second action that has the
// same effect, for a registry that does not publish the first one yet.

import { choicesFor } from "@intents/command/choices";
import type { CommandContext } from "@intents/command/context";
import { topActing } from "@intents/command/context";
import { valuesPlacement } from "@intents/command/jump";
import { type Action, actionsIn, slotsOf } from "@intents/command/model/actions";
import { commandAt, type Placement } from "@intents/command/parse";

import { parseRule } from "@/model/scope-rule";

/// A published action by its id without a version, and the values of its slots by their keys.
export interface ScopeCommand {
  action: string;
  values?: Readonly<Record<string, string>>;
}

const story = (name: string, values?: Record<string, string>): ScopeCommand => ({
  action: `solana.org/scope.story.${name}`,
  ...(values === undefined ? {} : { values }),
});

const scope = (name: string, values?: Record<string, string>): ScopeCommand => ({
  action: `solana.org/scope.${name}`,
  ...(values === undefined ? {} : { values }),
});

export const allowPublisher = (name: string) => [story("allowPublisher", { organization: name })];

/// The story that allows `rule`: a publisher, an action from any provider, or one provider.
export function allowRule(rule: string): ScopeCommand[] {
  const parsed = parseRule(rule);
  const body = rule.slice(rule.indexOf(":") + 1);

  switch (parsed?.kind) {
    case "org":
      return allowPublisher(body);
    case "interface":
      return [story("allowAction", { action: body })];
    case "impl":
      return [story("allowProvider", { provider: body })];
    case undefined:
      return addEntries([rule]);
  }
}

export const addEntries = (entries: readonly string[]) => [
  scope("widen", { entries: entries.join(",") }),
];

export const removeEntries = (entries: readonly string[]) => [
  scope("narrow", { remove: entries.join(",") }),
];

/// The named group of every send that the story can limit (`registry-values.ts`).
const SENDS = "sends";

export const LABELED_ONLY = [
  story("sendToLabeled", { actions: SENDS }),
  story("sendToContacts", { actions: SENDS }),
];

export const LIMIT_SENDS = [story("limitSend", { actions: SENDS })];

/// The sends and the scope changes, so the bunker can still change what it allows.
export const ONLY_SENDS = [story("onlyActions", { actions: `${SENDS},scope changes` })];

export const FREEZE = [story("freeze"), scope("setLock", { lock: "frozen" })];

export const ALLOW_LESS_ONLY = [story("allowLessOnly"), scope("setLock", { lock: "narrowOnly" })];

export const STOP_FOLLOWING = [story("stopFollowing"), scope("follow")];

export const CANCEL_CHANGE = [scope("cancelChange")];

/// A scope action by its name after `scope.`, such as `setLock` or `story.allowAction`.
export const setting = (name: string, values?: Record<string, string>) => [scope(name, values)];

export const guardAction = (name: string, values?: Record<string, string>): ScopeCommand => ({
  action: `solana.org/guard.${name}`,
  ...(values === undefined ? {} : { values }),
});

/// The command of `request` in `context`, with each value in the words that the bar reads, and the
/// caret at the first empty slot. `null` when the registry offers none of its actions.
export function placementOf(
  request: readonly ScopeCommand[],
  context: CommandContext
): Placement | null {
  const offered = actionsIn(context.offered, context.scope.kind);
  const found = request
    .map((command) => ({ command, action: offered.find((one) => one.id === command.action) }))
    .find((one): one is { command: ScopeCommand; action: Action } => one.action !== undefined);
  if (found === undefined) return null;

  const { action, command } = found;
  const values = command.values ?? {};
  if (Object.keys(values).length === 0) return commandAt(action, context.offered);

  const slot = { context, action, values: {}, acting: topActing(context) };
  const keys = Object.fromEntries(
    slotsOf(action).flatMap((step) => {
      const value = values[step.key];
      if (value === undefined) return [];

      // A value that no choice holds, such as a group's name, stays as the bar reads it.
      const keyOf = (one: string) =>
        choicesFor(step, slot).find((choice) => choice.value === one)?.key ?? one;
      return [[step.key, value.split(",").map(keyOf).join(",")]];
    })
  );
  const last = Object.keys(keys).at(-1) ?? "";
  return valuesPlacement(action, keys, last, context);
}

/// Two commands that run one after the other, as a typed `then` joins them.
export function chained(first: Placement, second: Placement): Placement {
  const text = `${first.text.trimEnd()} then ${second.text}`;

  return { text, caret: text.length };
}
