// Where each input of an interface takes its value from (`DESIGN.md`, 4.21). The interface states
// it, so the wallet holds no rule for any one action.

import type { BoundValue, InterfaceDefinition, InterfaceInput } from "@sdp/intents-client/service";

export type Input = InterfaceInput;

/// `acting`: the address that acts in the scope. `option`: an optional input or one with a default,
/// which the person can set after the template. `lookup`: a read fills an input that the person
/// could pick, such as a withdrawal's asset, which the vault fixes. The person may state it instead.
export type Role =
  | { kind: "acting" }
  | { kind: "newKey" }
  | { kind: "read"; read: string; output: string }
  | { kind: "lookup"; read: string; output: string }
  | { kind: "option"; fallback: BoundValue | null }
  | { kind: "stated" };

const FROM = /^\{reads\.(\w+)\.outputs\.(\w+)\}$/;
/// The read that suggests each bound that the person states (`DESIGN.md`, 4.21).
const QUOTE_READ = "quote";

export function roleOf(input: Input): Role {
  if (input.signer === true) return input.new === true ? { kind: "newKey" } : { kind: "acting" };

  const [, read, output] = FROM.exec(input.from ?? "") ?? [];
  if (read !== undefined && output !== undefined)
    return input.labelKind === undefined || read === QUOTE_READ
      ? { kind: "read", read, output }
      : { kind: "lookup", read, output };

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

/// The output that a reference such as `{outputs.shareMint}` names, or null.
export function referencedOutput(reference: string): string | null {
  return /^\{outputs\.(\w+)\}$/.exec(reference)?.[1] ?? null;
}

/// The read that `{reads.quote.outputs.minOut}` names.
export function referencedRead(reference: string | undefined): string | null {
  return FROM.exec(reference ?? "")?.[1] ?? null;
}

/// The inputs that name the mint of another input's amount, such as a collect's `tokenA`.
function unitMintInputs(definition: InterfaceDefinition): ReadonlySet<string> {
  return new Set(
    definition.inputs.flatMap((input) => {
      const unit = input.display?.amount;
      const name = unit !== undefined && "mint" in unit ? referencedInput(unit.mint) : null;
      return name === null ? [] : [name];
    })
  );
}

/// Each input that the person states although a read fills it: an input of the quote, or of a read
/// that an amount or a postcondition depends on. The read still fills the mint of an amount.
export function statedReadInputs(definition: InterfaceDefinition): ReadonlySet<string> {
  const unitMints = unitMintInputs(definition);
  const conditions = JSON.stringify(definition.postConditions);
  const related = definition.inputs.flatMap((input) => {
    const role = roleOf(input);
    return role.kind === "read" ? [{ input, read: role.read }] : [];
  });
  const economicReads = new Set(
    related
      .filter(
        ({ input, read }) =>
          read === QUOTE_READ ||
          input.display?.amount !== undefined ||
          (input.type !== "intent" && conditions.includes(`"{inputs.${input.name}}"`))
      )
      .map(({ read }) => read)
  );

  return new Set(
    related
      .filter(({ input, read }) => economicReads.has(read) && !unitMints.has(input.name))
      .map(({ input }) => input.name)
  );
}

/// The read output that fills the mint of an amount, such as the quote's `tokenA` for a collect's
/// `minA`, or null when the person or the interface names the mint.
export function unitMintOutput(
  definition: InterfaceDefinition,
  input: Input
): { read: string; output: string } | null {
  const unit = input.display?.amount;
  const name = unit !== undefined && "mint" in unit ? referencedInput(unit.mint) : null;
  const mint = definition.inputs.find((entry) => entry.name === name);
  if (mint === undefined || statedReadInputs(definition).has(mint.name)) return null;

  const role = roleOf(mint);
  return role.kind === "read" ? { read: role.read, output: role.output } : null;
}
