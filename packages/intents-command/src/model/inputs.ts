// Where each input of an interface takes its value from (`DESIGN.md`, 4.21). The interface states
// it, so the wallet holds no rule for any one action.

import type { BoundValue, InterfaceDefinition, InterfaceInput } from "@sdp/intents-client/service";

export type Input = InterfaceInput;

/// `acting`: the address that acts in the scope. `option`: an optional input or one with a default,
/// which the person can set after the template.
export type Role =
  | { kind: "acting" }
  | { kind: "newKey" }
  | { kind: "read"; read: string; output: string }
  | { kind: "option"; fallback: BoundValue | null }
  | { kind: "stated" };

const FROM = /^\{reads\.(\w+)\.outputs\.(\w+)\}$/;

export function roleOf(input: Input): Role {
  if (input.signer === true) return input.new === true ? { kind: "newKey" } : { kind: "acting" };

  const [, read, output] = FROM.exec(input.from ?? "") ?? [];
  if (read !== undefined && output !== undefined) return { kind: "read", read, output };

  if (input.default !== undefined || input.optional === true)
    return { kind: "option", fallback: input.default ?? null };

  return { kind: "stated" };
}

/// "proposeRemoveMember" as "propose remove member".
export function words(name: string): string {
  return name.replace(/([A-Z])/g, " $1").toLowerCase();
}

/// The words that name an input in a command, from its camelCase name. Every part stays, so
/// `tokenA` is "token a", and a single letter is never read as the article "a".
export function nameWords(name: string): string[] {
  return words(name)
    .split(/[\s_]+/)
    .filter((word) => word !== "");
}

export function capitalized(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/// The input that a reference such as `{inputs.mint}` names, or null.
export function referencedInput(reference: string): string | null {
  return /^\{inputs\.(\w+)\}$/.exec(reference)?.[1] ?? null;
}

export function statedReadInputs(definition: InterfaceDefinition): ReadonlySet<string> {
  const conditions = JSON.stringify(definition.postConditions);
  const related = definition.inputs.flatMap((input) => {
    const role = roleOf(input);
    return role.kind === "read" ? [{ input, read: role.read }] : [];
  });
  const economicReads = new Set(
    related
      .filter(
        ({ input, read }) =>
          read === "quote" ||
          input.display?.amount !== undefined ||
          (input.type !== "intent" && conditions.includes(`"{inputs.${input.name}}"`))
      )
      .map(({ read }) => read)
  );

  return new Set(
    related.filter(({ read }) => economicReads.has(read)).map(({ input }) => input.name)
  );
}
