// The commands that the scope page's sections write in the page's bar. Each one is the phrase of a
// published scope action, so the bar completes, plans and previews it as it does any action.

import { quoted } from "@intents/command/words";

import { parseRule } from "@/model/scope-rule";

/// A value of a list, in quotes when it holds a space, such as a restriction with its limits.
const listed = (values: readonly string[]) =>
  values.map((value) => (/\s/.test(value) ? quoted(value) : value)).join(", ");

export const addEntriesCommand = (entries: readonly string[]) => `add ${listed(entries)}`;

export const allowPublisherCommand = (name: string) => `allow everything from ${name}`;

/// The story that allows `rule`: a publisher, an action from any provider, or one provider.
export function allowRuleCommand(rule: string): string {
  const parsed = parseRule(rule);
  const body = rule.slice(rule.indexOf(":") + 1);

  switch (parsed?.kind) {
    case "org":
      return allowPublisherCommand(body);
    case "interface":
      return `allow any provider of ${body}`;
    case "impl":
      return `allow just ${body}`;
    case undefined:
      return addEntriesCommand([rule]);
  }
}

export const removeCommand = (entries: readonly string[]) =>
  `narrow scope remove ${listed(entries)}`;

export const contactsCommand = (action: string) => `let only contacts receive ${action}`;

export const limitSendCommand = (action: string) => `limit each ${action} to `;

/// The texts that turn on the scope guard of the bunker's own scope: the vault's counter when it has
/// none, then the guard with the scope's config. The guard refuses every text without either.
export function turnOnGuardCommand(guard: {
  program: string;
  config: string;
  vault: string;
  counterExists: boolean;
}): string {
  const add = `add guard ${guard.program} with config ${guard.config}`;

  return guard.counterExists ? add : `start guard counter of ${guard.vault} then ${add}`;
}
