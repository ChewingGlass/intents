// The values a slot accepts, from its type and label kind only. A mint takes the acting holdings,
// the live entries of its kind and the organization's mints. An address takes the live entries, the
// organization's entries and the book's entries of its label kind, or the whole book when it has
// none. A multisig's account neither holds funds nor signs, so a label of a multisig is left out of every
// slot that does not ask for a multisig or a label's own address. A recipient slot takes the vault of a
// followed multisig under the multisig's name. Every other label shows under its own name. An amount that the action sends takes `all` of a held mint, half of it, and what an earlier
// intent of the plan adds of it.

import type { LabelEntry } from "@intents/client/service";
import { type Action, implementationName, slotsOf } from "#/model/actions";
import { isAddress, short } from "#/model/addresses";
import type { SlotStep } from "#/model/grammar";
import { type Holding, heldText, unitsText } from "#/model/holdings";
import { referencedInput, words } from "#/model/inputs";
import { liveEntries, SCOPE_LABEL_KIND } from "#/model/live";
import { namedValues } from "#/model/named-values";
import { isRecipientKind } from "#/model/recipients";
import { OWN_SCOPE_KIND, SCOPE_RULE_KIND } from "#/model/slot-type";

import { type ChainSource, chainSources, sourcesOf } from "./chain";
import { type Acting, type CommandContext, liveContext } from "./context";
import { lookedUp } from "./lookups";
import { sendsMint, spendsAmount } from "./outflows";
import { proposalVerb } from "./proposal-verb";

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
    detail: `${heldText(holding)} held`,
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
/// held positions, and the organization's mints. A slot of another kind than a plain mint, such as
/// a liquidity position, takes no plain holding.
export function knownMints(slot: SlotContext, kind: string | null): Choice[] {
  const plain = kind === null || kind === "mint";
  const held = plain ? slot.acting.holdings.map(holdingChoice) : [];
  const live = liveEntries(kind, liveContext(slot.context, slot.acting, slot.action));
  return unique([...held, ...live, ...listEntries(slot, kind ?? "mint").map(listChoice)]);
}

/// The outputs of earlier intents that `typed` names, whatever their mint.
export function outputsNamed(typed: string, slot: SlotContext): ChainSource[] {
  return slot.acting.earlier
    .flatMap(sourcesOf)
    .filter(({ from }) => namesMatch(words(from.output), typed));
}

/// The mints of the earlier outputs that the command's amount of `mintKey` already names.
function chainedMints(mintKey: string, slot: SlotContext): (string | null)[] {
  return slot.action.phrase.steps.flatMap((step) => {
    const unit = step.kind === "slot" ? step.type.unit : null;
    const counts = unit !== null && "mint" in unit && referencedInput(unit.mint) === mintKey;
    return step.kind === "slot" && counts
      ? outputsNamed(slot.values[step.key] ?? "", slot).map(({ mint }) => mint)
      : [];
  });
}

/// A mint that the action sends takes only what the acting address holds. The mint of the earlier
/// output that the amount names comes first.
function mintChoices(step: SlotStep, slot: SlotContext, kind: string | null): Choice[] {
  if (!sendsMint(slot.action, step.key)) return knownMints(slot, kind);

  const chained = chainedMints(step.key, slot);
  const held = slot.acting.holdings.map(holdingChoice);
  return [
    ...held.filter((choice) => chained.includes(choice.value)),
    ...held.filter((choice) => !chained.includes(choice.value)),
  ];
}

/// The interfaces whose address list names entries of a label book, such as "forget <address>".
const NAMES_BOOK_ENTRIES: ReadonlySet<string> = new Set([
  "solana.org/labels.add",
  "solana.org/labels.remove",
  "solana.org/registry.addLabels",
  "solana.org/registry.removeLabels",
]);

/// Whether `step` leaves out the accounts of multisigs, which cannot receive funds.
export function refusesMultisigAccount(action: Action, step: SlotStep): boolean {
  return refusesBookKind(action, step, SCOPE_LABEL_KIND);
}

/// Whether `step` leaves out the book entries of `kind`, because they name accounts that cannot
/// receive funds. A slot of that kind and an action that edits the book take them.
function refusesBookKind(action: Action, step: SlotStep, kind: string): boolean {
  return (
    !isRecipientKind(kind) && step.type.labelKind !== kind && !NAMES_BOOK_ENTRIES.has(action.id)
  );
}

/// The owner's other wallets and the vaults of the followed multisigs, for a slot that takes one
/// address of any kind, such as a recipient.
function ownVaultChoices(slot: SlotContext, step: SlotStep): Choice[] {
  if (step.type.labelKind !== null || step.type.list) return [];

  const { siblings = [], multisigs } = slot.context.wallet;
  return [
    ...siblings.map(({ name, address }) => vaultChoice(name, address, "your bunker")),
    ...(refusesMultisigAccount(slot.action, step)
      ? multisigs.map(({ name, vault }) =>
          vaultChoice(name, vault, vault === slot.acting.address ? "this vault" : "multisig vault")
        )
      : []),
  ];
}

function vaultChoice(name: string, address: string, owner: string): Choice {
  const detail = `${owner} · ${short(address)}`;
  return { key: name, names: [address], label: name, detail, value: address };
}

/// The acting address comes last and says so, because a command seldom sends to its own vault.
function addressChoices(slot: SlotContext, step: SlotStep): Choice[] {
  const kind = step.type.labelKind;
  const own = (address: string) => address === slot.acting.address;
  const book = slot.context.wallet.book
    .filter((entry) => kind === null || entry.kind === kind)
    .filter((entry) => !refusesBookKind(slot.action, step, entry.kind))
    .map((entry) => {
      const { address } = entry;
      const detail = own(address) ? `this vault · ${short(address)}` : short(address);
      return { key: entry.name, names: [address], label: entry.name, detail, value: address };
    });
  const live = liveEntries(kind, liveContext(slot.context, slot.acting, slot.action));
  const listed = listEntries(slot, kind).map(listChoice);
  const all = unique([...live, ...listed, ...book, ...ownVaultChoices(slot, step)]);

  return [
    ...all.filter((choice) => !own(choice.value)),
    ...all.filter((choice) => own(choice.value)),
  ];
}

/// The mint of an amount: the mint that the interface names, or the one that the slot of its mint or
/// a lookup names.
export function amountMint(step: SlotStep, slot: SlotContext): string | undefined {
  const unit = step.type.unit;
  if (unit === null || !("mint" in unit)) return undefined;

  if (isAddress(unit.mint)) return unit.mint;

  const input = referencedInput(unit.mint);
  const typed = input === null ? "" : (slot.values[input] ?? "");
  return input === null || typed === ""
    ? lookedUp(slot, unit.mint)
    : resolvedValue(choicesFor(mintStep(input), slot), typed);
}

/// The holding that an amount counts, once the slot of its mint or a lookup names one.
export function amountHolding(step: SlotStep, slot: SlotContext): Holding | undefined {
  const mint = amountMint(step, slot);
  return slot.acting.holdings.find((holding) => holding.mint === mint);
}

function mintStep(input: string): SlotStep {
  const type = { kind: "mint" as const, list: false, base: "mint", labelKind: "mint", unit: null };
  return { kind: "slot", key: input, label: input, type, hint: "" };
}

/// What an amount can read from the earlier intents of the plan.
function amountSources(step: SlotStep, slot: SlotContext): ChainSource[] {
  if (slot.acting.earlier.length === 0) return [];

  const unit = step.type.unit;
  const mintInput = unit !== null && "mint" in unit ? referencedInput(unit.mint) : null;
  const inputs = mintInput === null ? {} : { [mintInput]: amountMint(step, slot) };
  return chainSources(
    slot.acting.earlier,
    { definition: slot.action.definition, inputs },
    step.key
  );
}

/// The earlier output that `typed` names in an amount slot, by the output's name.
export function chainedAmount(
  step: SlotStep,
  typed: string,
  slot: SlotContext
): ChainSource | undefined {
  return amountSources(step, slot).find(({ from }) => namesMatch(words(from.output), typed));
}

/// What the earlier intents add, whatever its mint, so that a problem can name the wrong mint.
export function earlierAmounts(slot: SlotContext): Choice[] {
  return slot.acting.earlier.flatMap(sourcesOf).map((source) => sourceChoice(source, slot));
}

function sourceChoice({ from, mint, planning }: ChainSource, slot: SlotContext): Choice {
  const known = knownMints(slot, "mint").find((choice) => choice.value === mint)?.label;
  const token = known ?? (mint === null ? words(from.output) : short(mint));
  const number = from.intent + 1;
  return {
    key: words(from.output),
    names: [],
    label: `all ${token} from step ${number}`,
    detail: planning
      ? `step ${number} is still being prepared`
      : `what step ${number} adds, known only when it runs`,
    value: from.output,
  };
}

/// `all` and half of what the acting address holds of the amount's mint, when the action sends it.
function heldChoices(step: SlotStep, slot: SlotContext): Choice[] {
  const holding = spendsAmount(slot.action, step.key) ? amountHolding(step, slot) : undefined;
  if (holding === undefined || holding.units === "0") return [];

  const half = unitsText(BigInt(holding.units) / 2n, holding.decimals);
  const all = { key: "all", names: [], label: "all", value: holding.units };
  return [
    { ...all, detail: `${heldText(holding)} ${holding.symbol} held` },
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

/// The rules of the wallet's own scope, when the command acts on that scope, which it does unless
/// it names another. No other scope is read.
function scopeRuleChoices(slot: SlotContext): Choice[] {
  const { ownScope, ownScopeRules = [] } = slot.context.wallet;
  const scopeStep = slotsOf(slot.action).find((step) => step.type.labelKind === OWN_SCOPE_KIND);
  if (ownScope === undefined || scopeStep === undefined) return [];

  const typed = slot.values[scopeStep.key] ?? "";
  const named = typed === "" ? ownScope : resolvedValue(choicesFor(scopeStep, slot), typed);
  return named !== ownScope
    ? []
    : ownScopeRules.map((rule) => ({
        key: rule,
        names: [],
        label: rule,
        detail: "a rule of this bunker's scope",
        value: rule,
      }));
}

/// The named values of `step`'s label kind that the other slots of the command allow
/// (`NamedValue.requires`).
function namedChoices(step: SlotStep, slot: SlotContext): Choice[] {
  const slots = slotsOf(slot.action);
  const holds = ({ kind, value }: { kind: string; value: string }) => {
    const other = slots.find((candidate) => candidate.type.labelKind === kind);
    const typed = other === undefined ? "" : (slot.values[other.key] ?? "");

    return (
      other === undefined || typed === "" || resolvedValue(choicesFor(other, slot), typed) === value
    );
  };

  return namedValues(step.type.labelKind, slot.context.offered)
    .filter((named) => (named.requires ?? []).every(holds))
    .map(({ name, value, detail, label }) => ({
      key: name,
      names: label === undefined ? [value] : [value, label],
      label: label ?? name,
      detail,
      value,
    }));
}

export function choicesFor(step: SlotStep, slot: SlotContext): Choice[] {
  const { kind, labelKind } = step.type;

  switch (kind) {
    case "mint":
      return mintChoices(step, slot, labelKind);
    case "address":
      return addressChoices(slot, step);
    case "amount":
      return [
        ...amountSources(step, slot).map((source) => sourceChoice(source, slot)),
        ...heldChoices(step, slot),
      ];
    case "integer":
      if (namedValues(labelKind, slot.context.offered).length > 0) return namedChoices(step, slot);

      return liveEntries(labelKind, {
        ...liveContext(slot.context, slot.acting, slot.action),
        verb: proposalVerb(slot.action, slot.context.offered),
      });
    case "bool":
      return FLAGS;
    case "implementation":
      return implementationChoices(slot);
    case "string":
      if (labelKind === SCOPE_RULE_KIND) return scopeRuleChoices(slot);

      return namedChoices(step, slot);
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
