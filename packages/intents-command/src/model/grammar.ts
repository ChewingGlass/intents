// An action's command grammar, from its interface's display and input declarations only. The
// leading words are the verb, and the words between inputs are fillers. The options are the optional
// and default inputs, each lookup input, each unbound read input, and `via`, which picks the
// implementation.

import type { BoundValue, InterfaceDefinition } from "@intents/client/service";

import {
  capitalized,
  type Input,
  nameWords,
  referencedInput,
  referencedOutput,
  roleOf,
  statedReadInputs,
  words,
} from "./inputs";
import { SCOPE_LABEL_KIND } from "./live";
import { type OfferedImplementation, withoutVersion } from "./offered";
import {
  hintOf,
  IMPLEMENTATION_TYPE,
  OWN_SCOPE_KIND,
  type SlotType,
  slotTypeOf,
} from "./slot-type";

/// Where the person acts: their own vault, or one multisig they belong to.
export type ScopeKind = "wallet" | "multisig";

export interface SlotStep {
  kind: "slot";
  /// An input's name, `<read>.<input>` for a read's input, or `VIA`.
  key: string;
  label: string;
  type: SlotType;
  hint: string;
  /// A template slot that the command may leave empty, which then takes the input's default.
  optional?: true;
  /// The unit that the display writes after a whole number, such as "bps". A command may type it.
  unitWord?: string;
}

export type Step = { kind: "word"; words: string[] } | SlotStep;

/// An input that a command may set after its template, by the words of its name, as in "memo hi".
/// `fallback` names what the wallet sends when the command leaves it out.
/// `implementation` marks an implementation's own input, which the interface lacks.
export interface OptionStep {
  words: string[];
  slot: SlotStep;
  fallback: string;
  required?: true;
  implementation?: true;
}

export interface Phrase {
  verb: string;
  steps: Step[];
  options: OptionStep[];
}

export const VIA = "@via";

/// The word that ends one step of a plan and starts the next (`then.ts`).
export const THEN = "then";

const REFERENCE = /\{(inputs|outputs)\.(\w+)\}/g;
/// The other words that a filler word takes, as a person says "swap 1 sol to usdc". A filler's
/// first word is the one that the box writes. The parse takes a synonym only where it names nothing
/// else of the command (`parse.ts`, `exactHit`).
const FILLER_SYNONYMS: Readonly<Record<string, readonly string[]>> = {
  for: ["to"],
  to: ["for"],
  into: ["in"],
  in: ["into"],
};
const ARTICLES = new Set(["the", "a", "an"]);

export const wordsIn = (text: string) =>
  text
    .toLowerCase()
    .replace(/[():;,.]/g, " ")
    .split(/\s+/)
    .filter((word) => word !== "" && !ARTICLES.has(word));

export function slotStep(key: string, name: string, type: SlotType): SlotStep {
  return { kind: "slot", key, label: capitalized(words(name)), type, hint: hintOf(type) };
}

/// Whether the scope fills the input, as a multisig's page fills its multisig.
export function scopeFills(input: Input, scope: ScopeKind): boolean {
  return (
    scope === "multisig" && input.labelKind === SCOPE_LABEL_KIND && roleOf(input).kind === "stated"
  );
}

/// Whether the wallet fills the input with its own scope, as it fills the acting address. A command
/// names another scope with the input's words, as in "freeze scope <address>".
export function ownScopeFills(input: Input, scope: ScopeKind): boolean {
  const type = slotTypeOf(input);

  return (
    scope === "wallet" &&
    roleOf(input).kind === "stated" &&
    type?.kind === "address" &&
    type.labelKind === OWN_SCOPE_KIND
  );
}

/// The inputs that the scope fills: a multisig's page fills its multisig, and a wallet its own scope.
const filledByScope = (input: Input, scope: ScopeKind) =>
  scopeFills(input, scope) || ownScopeFills(input, scope);

/// `filled` names an input that the scope fills, whose words the verb leaves out.
type Piece =
  | { kind: "text"; text: string }
  | { kind: "slot"; step: SlotStep }
  | { kind: "dropped"; filled?: string };

/// The word after a slot when the input's name also ends in it, such as "bps" for `shareBps`.
function unitWordOf(name: string, after: string): string | undefined {
  const [word] = wordsIn(after);
  return word === nameWords(name).at(-1) ? word : undefined;
}

/// `withOptions` also makes a slot of each option input that the display places, as an optional
/// slot. A phrase takes it when no stated input makes a slot, so the display's words still lead to
/// the value, as in "set maximum message lifetime to 600".
function piecesOf(
  definition: InterfaceDefinition,
  scope: ScopeKind,
  withOptions: boolean
): Piece[] {
  const used = new Set<string>();
  const parts = definition.display.split(REFERENCE);

  return parts.flatMap((part, index): Piece[] => {
    if (index % 3 === 0) return [{ kind: "text", text: part }];
    if (index % 3 === 1) return [];

    const input =
      parts[index - 1] === "inputs" ? definition.inputs.find((i) => i.name === part) : undefined;
    const type = input === undefined ? null : slotTypeOf(input);
    const role = input === undefined ? null : roleOf(input).kind;
    const stated = input !== undefined && role === "stated" && !filledByScope(input, scope);
    const optional = withOptions && role === "option";
    if (input !== undefined && filledByScope(input, scope))
      return [{ kind: "dropped", filled: part }];
    if (input === undefined || type === null || !(stated || optional) || used.has(part))
      return [{ kind: "dropped" }];

    used.add(part);
    const unitWord = type.kind === "integer" ? unitWordOf(part, parts[index + 1] ?? "") : undefined;
    const step: SlotStep = {
      ...slotStep(part, part, type),
      ...(optional ? { optional: true } : {}),
      ...(unitWord === undefined ? {} : { unitWord }),
    };
    return [{ kind: "slot", step }];
  });
}

/// The steps after the verb. A filler word stays only when a slot follows it, so an input that the
/// wallet fills takes its filler words with it. An input that the scope fills takes only its own
/// words, so "{inputs.actions} to labeled addresses in scope {inputs.scope}" keeps "to labeled
/// addresses" as the phrase's tail. A slot reads its own unit word. An intent slot takes the rest of the command, so the slots after
/// it move before it.
function stepsOf(pieces: Piece[]): Step[] {
  const placed = pieces.flatMap((piece, index): { step: Step; tail: boolean }[] => {
    const next = pieces[index + 1];
    if (piece.kind === "slot") return [{ step: piece.step, tail: false }];
    if (piece.kind === "dropped") return [];
    if (next?.kind !== "dropped") return wordSteps(wordsIn(piece.text), false);

    const kept = next.filled === undefined ? null : withoutFilledName(piece.text, next.filled);
    const before = pieces[index - 1];
    const unit = before?.kind === "slot" ? before.step.unitWord : undefined;
    return wordSteps(
      (kept ?? []).filter((word, at) => at > 0 || word !== unit),
      true
    );
  });
  const lastSlot = placed.map(({ step }) => step.kind === "slot").lastIndexOf(true);
  const trimmed = placed
    .filter(({ tail }, index) => index <= lastSlot || (lastSlot !== -1 && tail))
    .map(({ step }) => step);
  const intentAt = trimmed.findIndex((step) => step.kind === "slot" && step.type.kind === "intent");

  return intentAt === -1
    ? trimmed
    : [
        ...withoutLeadingOf([...trimmed.slice(0, intentAt), ...trimmed.slice(intentAt + 1)]),
        ...trimmed.slice(intentAt, intentAt + 1),
      ];
}

const wordSteps = (words: string[], tail: boolean) =>
  words.map((word) => ({
    step: { kind: "word" as const, words: [word, ...(FILLER_SYNONYMS[word] ?? [])] },
    tail,
  }));

/// The "of" that joined the moved intent to its owner. "Add <intent> as transaction 1 of batch 13"
/// then reads "add batch 13 <intent>".
function withoutLeadingOf(steps: Step[]): Step[] {
  const [first, ...rest] = steps;
  return first?.kind === "word" && first.words[0] === "of" ? rest : steps;
}

function fallbackText(value: BoundValue | null): string {
  if (value === null) return "none";
  if (Array.isArray(value)) return value.join(", ");

  const input = typeof value === "string" ? referencedInput(value) : null;
  return input === null ? String(value) : `the ${words(input)}`;
}

export const OWN_SCOPE_FALLBACK = "this bunker's scope";

function inputOptions(
  definition: InterfaceDefinition,
  named: ReadonlySet<string>,
  scope: ScopeKind
): OptionStep[] {
  return definition.inputs.flatMap((input): OptionStep[] => {
    const role = roleOf(input);
    const type = slotTypeOf(input);
    const own = ownScopeFills(input, scope);
    if ((role.kind !== "option" && !own) || type === null || named.has(input.name)) return [];

    const slot = slotStep(input.name, input.name, type);
    const fallback = role.kind === "option" ? fallbackText(role.fallback) : OWN_SCOPE_FALLBACK;
    return [{ words: nameWords(input.name), slot, fallback }];
  });
}

/// Whether the read that fills `input` reports the output `output`, as a stake quote reports the
/// pool's mint. The wallet then reads the bound's mint from the quote.
function readReports(
  definition: InterfaceDefinition,
  definitions: ReadonlyMap<string, InterfaceDefinition>,
  input: Input,
  output: string
): boolean {
  const role = roleOf(input);
  const read = (definition.reads ?? []).find(
    (one) => role.kind === "read" && one.name === role.read
  );
  const reader = read === undefined ? undefined : definitions.get(withoutVersion(read.interface));
  return (reader?.outputs ?? []).some((one) => one.name === output);
}

function statedReadOptions(
  definition: InterfaceDefinition,
  definitions: ReadonlyMap<string, InterfaceDefinition>
): OptionStep[] {
  const stated = statedReadInputs(definition);
  return definition.inputs.flatMap((input): OptionStep[] => {
    if (!stated.has(input.name)) return [];

    const type = slotTypeOf(input);
    if (type === null) return [];

    const output =
      type.unit !== null && "mint" in type.unit ? referencedOutput(type.unit.mint) : null;
    if (output === null || readReports(definition, definitions, input, output)) {
      const slot = slotStep(input.name, input.name, type);
      return [{ words: nameWords(input.name), slot, fallback: "required", required: true }];
    }

    // Without a read that reports the mint, the wallet learns it only from the plan, so the bound
    // takes base units.
    const units = slotStep(input.name, input.name, { ...type, kind: "integer", unit: null });
    const slot = { ...units, hint: `${units.hint} in ${words(output)} base units` };
    return [{ words: nameWords(input.name), slot, fallback: "required", required: true }];
  });
}

/// Each input that a lookup read fills. The person may state it, as for a vault without a lookup.
function lookupOptions(definition: InterfaceDefinition): OptionStep[] {
  return definition.inputs.flatMap((input): OptionStep[] => {
    const role = roleOf(input);
    const type = slotTypeOf(input);
    if (role.kind !== "lookup" || type === null) return [];

    const slot = slotStep(input.name, input.name, type);
    const fallback = `the ${words(role.output)} from the ${words(role.read)} lookup`;
    return [{ words: nameWords(input.name), slot, fallback }];
  });
}

/// Each read input that the interface leaves unbound, which takes the read interface's default. A
/// quote's inputs, such as its slippage, change what the quote suggests for a stated bound.
function readOptions(
  definition: InterfaceDefinition,
  definitions: ReadonlyMap<string, InterfaceDefinition>
): OptionStep[] {
  const used = definition.inputs.flatMap((input) => {
    const role = roleOf(input);
    return role.kind === "read" ? [role.read] : [];
  });
  return (definition.reads ?? [])
    .filter((read) => used.includes(read.name))
    .flatMap((read) => {
      const readDefinition = definitions.get(withoutVersion(read.interface));
      const unbound = (readDefinition?.inputs ?? []).filter(
        (input) => !(input.name in read.inputs)
      );

      return unbound.flatMap((input): OptionStep[] => {
        const type = slotTypeOf(input);
        if (type === null) return [];

        const slot = slotStep(`${read.name}.${input.name}`, input.name, type);
        return [
          {
            words: nameWords(input.name),
            slot,
            fallback: fallbackText(input.default ?? null),
          },
        ];
      });
    });
}

/// Each own input of an implementation, once by name. The implementation's read fills
/// it, and a typed value overrides the read.
function implementationOptions(
  definition: InterfaceDefinition,
  implementations: readonly OfferedImplementation[]
): OptionStep[] {
  const own = implementations.flatMap((implementation) => implementation.inputs ?? []);
  const named = new Set(definition.inputs.map((input) => input.name));
  const unique = own.filter(
    (input, index) =>
      !named.has(input.name) && own.findIndex((other) => other.name === input.name) === index
  );

  return unique.flatMap((input): OptionStep[] => {
    const type = slotTypeOf(input);
    if (type === null) return [];

    const slot = slotStep(input.name, input.name, type);
    const fallback = input.from === undefined ? "none" : "looked up for you";
    return [{ words: nameWords(input.name), slot, fallback, implementation: true }];
  });
}

const PREPOSITIONS: ReadonlySet<string> = new Set(["in", "of", "for", "to", "under", "from", "on"]);

/// The words of `text` before a preposition and the name of the input `filled`, which the scope
/// fills, or null when `text` does not end with them.
function withoutFilledName(text: string, filled: string): string[] | null {
  const all = wordsIn(text);
  const name = nameWords(filled);
  const cut = all.length - name.length - 1;
  const named = cut >= 0 && all.slice(cut + 1).join(" ") === name.join(" ");

  return named && PREPOSITIONS.has(all[cut] ?? "") ? all.slice(0, cut) : null;
}

/// The verb without the words that name an input that the scope fills, so "Set the lock of scope
/// {inputs.scope} to {inputs.lock}" reads "set lock to frozen".
function verbOf(lead: Piece | undefined, next: Piece | undefined): string[] {
  const text = lead?.kind === "text" ? lead.text : "";
  const verb =
    next?.kind === "dropped" && next.filled !== undefined
      ? withoutFilledName(text, next.filled)
      : null;

  return verb === null || verb.length === 0 ? wordsIn(text) : verb;
}

const VIA_OPTION: OptionStep = {
  words: ["via"],
  slot: { ...slotStep(VIA, "implementation", IMPLEMENTATION_TYPE), label: "Route" },
  fallback: "picked for you",
};

/// The grammar of an interface in a scope, or null when its display has no verb or a stated input
/// has a type that nobody types, such as bytes.
export function phraseOf(
  definition: InterfaceDefinition,
  definitions: ReadonlyMap<string, InterfaceDefinition>,
  scope: ScopeKind,
  implementations: readonly OfferedImplementation[] = []
): Phrase | null {
  const untyped = definition.inputs.some(
    (input) => roleOf(input).kind === "stated" && slotTypeOf(input) === null
  );
  if (untyped) return null;

  const stated = piecesOf(definition, scope, false);
  const pieces = stated.some((piece) => piece.kind === "slot")
    ? stated
    : piecesOf(definition, scope, true);
  const [lead, ...rest] = pieces;
  const verb = verbOf(lead, rest[0]);
  if (verb.length === 0) return null;

  const steps = stepsOf(rest);
  const named = new Set(steps.flatMap((step) => (step.kind === "slot" ? [step.key] : [])));
  const missing = definition.inputs.filter(
    (input) =>
      roleOf(input).kind === "stated" && !filledByScope(input, scope) && !named.has(input.name)
  );
  const appended = missing.flatMap((input): Step[] => {
    const type = slotTypeOf(input);
    return type === null ? [] : [slotStep(input.name, input.name, type)];
  });

  return {
    verb: verb.join(" "),
    steps: [...steps, ...appended],
    options: [
      ...inputOptions(definition, named, scope),
      ...statedReadOptions(definition, definitions),
      ...lookupOptions(definition),
      ...readOptions(definition, definitions),
      ...implementationOptions(definition, implementations),
      VIA_OPTION,
    ],
  };
}
