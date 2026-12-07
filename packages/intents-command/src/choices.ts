// The values a slot accepts, from its type and label kind only. A mint takes the acting holdings,
// the live entries of its kind and the organization's mints. An address takes the live entries, the
// organization's entries and the book's entries of its label kind, or the whole book and then the
// acting vault when it has none. An amount takes `all` of a held mint, and half of it.

import type { LabelEntry } from "@sdp/intents-client/service";
import { type Action, implementationName } from "#/model/actions";
import { isAddress, short } from "#/model/addresses";
import type { SlotStep } from "#/model/grammar";
import { formatAmount, type Holding, unitsText } from "#/model/holdings";
import { referencedInput } from "#/model/inputs";
import { liveEntries } from "#/model/live";
import { type Acting, type CommandContext, liveContext } from "./context";
import { sendsMint } from "./outflows";

export interface Choice {
  /// The word a suggestion inserts.
  key: string;
  /// Other words and phrases that name it. A phrase may span several words.
  names: string[];
  label: string;
  detail: string;
  /// What the intent takes: an address, a number, or an implementation's id.
  value: string;
  /// Set when the key's case matters, as an address's does.
  exact?: boolean;
}

/// What a slot's choices depend on: the command so far and where it acts.
export interface SlotContext {
  context: CommandContext;
  action: Action;
  values: Readonly<Record<string, string>>;
  acting: Acting;
}

const FLAGS: Choice[] = ["yes", "no"].map((answer) => ({
  key: answer,
  names: [],
  label: answer,
  detail: "",
  value: answer,
}));

function listEntries(slot: SlotContext, kind: string | null): readonly LabelEntry[] {
  const list = slot.action.definition.suggestions;
  const entries = list === undefined ? [] : (slot.context.offered.lists.get(list) ?? []);
  return entries.filter((entry) => kind !== null && entry.kind === kind);
}

function listChoice(entry: LabelEntry): Choice {
  return {
    key: entry.label,
    names: [entry.address],
    label: entry.label,
    detail: short(entry.address),
    value: entry.address,
  };
}

function holdingChoice(holding: Holding): Choice {
  return {
    key: holding.symbol,
    names: [holding.mint],
    label: holding.symbol,
    detail: `${formatAmount(holding.amount)} held`,
    value: holding.mint,
  };
}

function unique(choices: Choice[]): Choice[] {
  return choices
    .filter((choice, at) => choices.findIndex((other) => other.value === choice.value) === at)
    .map((choice) => ({
      ...choice,
      names: [
        ...new Set(
          choices
            .filter((other) => other.value === choice.value)
            .flatMap((other) => [other.key, ...other.names])
        ),
      ],
    }));
}

/// Every mint the page can name: the acting holdings, the live entries of the slot's kind, such as
/// held positions, and the organization's mints.
export function knownMints(slot: SlotContext, kind: string | null): Choice[] {
  const held = slot.acting.holdings.map(holdingChoice);
  const live = liveEntries(kind, liveContext(slot.context, slot.acting));
  return unique([...held, ...live, ...listEntries(slot, kind ?? "mint").map(listChoice)]);
}

/// A mint that the action sends takes only what the acting address holds.
function mintChoices(step: SlotStep, slot: SlotContext, kind: string | null): Choice[] {
  return sendsMint(slot.action, step.key)
    ? slot.acting.holdings.map(holdingChoice)
    : knownMints(slot, kind);
}

const SELF_NAMES = ["me", "my vault", "vault", "self"];

/// The address that acts, as a choice that the words of `SELF_NAMES` name: the vault, or the vault
/// of the multisig that a nested command acts in.
function selfChoice({ context, acting }: SlotContext): Choice {
  const owner = acting.address === context.wallet.vault ? "your" : acting.multisig?.name;
  return {
    key: acting.address,
    names: SELF_NAMES,
    label: short(acting.address),
    detail: `${owner ?? short(acting.address)} vault`,
    value: acting.address,
    exact: true,
  };
}

/// The choices with the acting vault among them once. A choice that already offers it, such as the
/// book's label for it, takes the self names. Else the vault goes after the book, so a contact
/// stays the first row, if the slot takes any address.
function withSelf(choices: Choice[], slot: SlotContext, anyAddress: boolean): Choice[] {
  const self = selfChoice(slot);
  const named = choices.map((choice) =>
    choice.value === self.value
      ? { ...choice, names: [...choice.names, ...self.names], detail: self.detail }
      : choice
  );
  const offered = choices.some((choice) => choice.value === self.value);
  return offered || !anyAddress ? named : [...named, self];
}

function addressChoices(slot: SlotContext, kind: string | null): Choice[] {
  const { wallet } = slot.context;
  const labeled = [
    ...wallet.book,
    ...wallet.multisigs.map((multisig) => ({ ...multisig, kind: "multisig" })),
  ];
  const book = labeled
    .filter((entry) => kind === null || entry.kind === kind)
    .map((entry) => ({
      key: entry.name,
      names: [entry.address],
      label: entry.name,
      detail: short(entry.address),
      value: entry.address,
    }));
  const live = liveEntries(kind, liveContext(slot.context, slot.acting));

  const choices = unique([...live, ...listEntries(slot, kind).map(listChoice), ...book]);
  return withSelf(choices, slot, kind === null);
}

/// The holding that an amount counts, once the slot of its mint names one.
export function amountHolding(step: SlotStep, slot: SlotContext): Holding | undefined {
  const unit = step.type.unit;
  const input = unit !== null && "mint" in unit ? referencedInput(unit.mint) : null;
  if (input === null) return undefined;

  const typed = slot.values[input] ?? "";
  const mint = resolvedValue(choicesFor(mintStep(input), slot), typed);
  return slot.acting.holdings.find((holding) => holding.mint === mint);
}

function mintStep(input: string): SlotStep {
  const type = { kind: "mint" as const, list: false, base: "mint", labelKind: "mint", unit: null };
  return { kind: "slot", key: input, label: input, type, hint: "" };
}

/// `all` and half of what the acting address holds of the amount's mint.
function amountChoices(step: SlotStep, slot: SlotContext): Choice[] {
  const holding = amountHolding(step, slot);
  if (holding === undefined) return [];

  const half = unitsText(BigInt(holding.units) / 2n, holding.decimals);
  const all = { key: "all", names: [], label: "all", value: holding.units };
  return [
    { ...all, detail: `${formatAmount(holding.amount)} ${holding.symbol} held` },
    { key: half, names: ["half"], label: "half", detail: `${half} ${holding.symbol}`, value: half },
  ];
}

function implementationChoices(slot: SlotContext): Choice[] {
  const { action, context } = slot;
  const approved = (context.offered.implementations.get(action.id) ?? []).map((entry) => entry.id);
  const ids = context.matches.get(action.id) ?? approved;

  return ids.map((id) => {
    const name = implementationName(id, action.id);
    return { key: name.replaceAll(" ", "-"), names: [name], label: name, detail: id, value: id };
  });
}

export function choicesFor(step: SlotStep, slot: SlotContext): Choice[] {
  const { kind, labelKind } = step.type;

  switch (kind) {
    case "mint":
      return mintChoices(step, slot, labelKind);
    case "address":
      return addressChoices(slot, labelKind);
    case "amount":
      return amountChoices(step, slot);
    case "integer":
      return liveEntries(labelKind, liveContext(slot.context, slot.acting));
    case "bool":
      return FLAGS;
    case "implementation":
      return implementationChoices(slot);
    case "string":
    case "intent":
      return [];
  }
}

function namesMatch(name: string, typed: string, exact = false): boolean {
  return exact || isAddress(name) ? name === typed : name.toLowerCase() === typed.toLowerCase();
}

export function resolvedValue(choices: Choice[], typed: string): string {
  if (isAddress(typed)) return typed;

  const values = new Set(
    choices
      .filter(
        (choice) =>
          choice.value === typed ||
          namesMatch(choice.key, typed, choice.exact) ||
          choice.names.some((name) => namesMatch(name, typed))
      )
      .map((choice) => choice.value)
  );

  const [only] = values;
  return values.size === 1 && only !== undefined ? only : typed;
}

/// Whether typed text names an address: a choice, or a pasted address.
export function namesAddress(choices: Choice[], typed: string): boolean {
  return isAddress(resolvedValue(choices, typed));
}
