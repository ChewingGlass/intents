// Probes ask `matches` about a command before it is whole, so a refusal shows at its value: a stake
// below the minimum, a vault of another asset, a mint that the vault cannot issue. A probe fills each
// empty slot with its first choice or a stand-in. A refusal of a stand-in, or of an input that only a
// lookup fills, says nothing about the command. So a probe counts its refusals only when each one
// names a value that the person gave. One cache in the context keeps the results by the values asked
// for, so each probe runs once.

import { choicesFor, type SlotContext } from "./choices";
import { actingKey, type CommandContext } from "./context";
import type { SlotStep } from "./model/grammar";
import type { Parsed } from "./parse";

/// A refusal of an implementation, by the input that its failed `applies` check reads.
export interface ProbeRefusal {
  input: string;
  message: string;
}

/// `applies`: an approved implementation applies. `refused`: none does, and each approved
/// implementation names the input of its refusal.
export type ProbeResult =
  | { kind: "applies" }
  | { kind: "refused"; refusals: ProbeRefusal[] }
  | { kind: "unknown" };

export type Probes = ReadonlyMap<string, ProbeResult>;

export const NO_PROBES: Probes = new Map();

/// One probe: its cache key, and the command with every slot filled.
export interface ProbeRequest {
  key: string;
  parsed: Parsed;
}

/// A slot whose rows the probes rank lists at most this many choices, so a rest asks few probes.
const ROW_PROBES = 10;

const STAND_IN_ADDRESS = "11111111111111111111111111111111";

/// The text that a probe puts in an empty slot.
function standIn(step: SlotStep, slot: SlotContext): string {
  const [first] = choicesFor(step, slot);
  if (first !== undefined) return first.key;

  switch (step.type.kind) {
    case "mint":
    case "address":
      return STAND_IN_ADDRESS;
    case "amount":
    case "integer":
      return "1";
    case "bool":
      return "no";
    case "string":
    case "implementation":
    case "intent":
      return "x";
  }
}

const templateSlots = (parsed: Parsed): SlotStep[] =>
  (parsed.action?.phrase.steps ?? []).flatMap((step) => (step.kind === "slot" ? [step] : []));

export const probeKey = (parsed: Parsed): string =>
  JSON.stringify([parsed.action?.id ?? null, parsed.values, actingKey(parsed.acting)]);

function filled(parsed: Parsed, context: CommandContext, set: Record<string, string>): Parsed {
  const { action } = parsed;
  if (action === null) return parsed;

  const slot: SlotContext = { context, action, values: parsed.values, acting: parsed.acting };
  const empty = templateSlots(parsed).filter((step) => (parsed.values[step.key] ?? "") === "");
  const standIns = Object.fromEntries(empty.map((step) => [step.key, standIn(step, slot)]));
  return { ...parsed, values: { ...parsed.values, ...standIns, ...set } };
}

/// The slot whose rows the probes rank: the next empty template slot that takes a pick.
export function rankedSlot(parsed: Parsed, context: CommandContext): SlotStep | null {
  const { action } = parsed;
  if (action === null) return null;

  const next = templateSlots(parsed).find((step) => (parsed.values[step.key] ?? "") === "");
  const picks =
    next?.type.kind === "mint" || (next?.type.kind === "address" && next.type.labelKind !== null);
  if (next === undefined || !picks) return null;

  const slot: SlotContext = { context, action, values: parsed.values, acting: parsed.acting };
  return choicesFor(next, slot).length <= ROW_PROBES ? next : null;
}

/// The probe of a row: the command with the row's choice in `step`.
export function rowProbe(parsed: Parsed, context: CommandContext, step: SlotStep, choice: string) {
  const probe = filled(parsed, context, { [step.key]: choice });
  return { key: `row ${probeKey(probe)}`, parsed: probe };
}

/// The probes that the command wants at a rest: the command with its typed values, and one for each
/// row of the next slot that takes a pick. A whole command, or one with an intent slot, wants none.
export function wantedProbes(parsed: Parsed, context: CommandContext): ProbeRequest[] {
  const { action } = parsed;
  if (action === null || parsed.nested !== null) return [];
  if (action.phrase.steps.some((step) => step.kind === "slot" && step.type.kind === "intent"))
    return [];

  const empty = templateSlots(parsed).some((step) => (parsed.values[step.key] ?? "") === "");
  if (!empty) return [];

  const whole = filled(parsed, context, {});
  const own = [{ key: `typed ${probeKey(whole)}`, parsed: whole }];
  const step = rankedSlot(parsed, context);
  if (step === null) return own;

  const slot: SlotContext = { context, action, values: parsed.values, acting: parsed.acting };
  const rows = choicesFor(step, slot).map((choice) => rowProbe(parsed, context, step, choice.key));
  return [...own, ...rows];
}

/// The key of a refusal of the acting address, such as a registry action that the vault cannot sign.
export const ACTING = "@acting";

const signerInputs = (parsed: Parsed): Set<string> =>
  new Set(
    (parsed.action?.definition.inputs ?? [])
      .filter((input) => input.signer === true && input.new !== true)
      .map((input) => input.name)
  );

/// The refusals of `result` when each one names an input in `given`, and none otherwise.
function settledRefusals(
  result: ProbeResult | undefined,
  given: (input: string) => boolean
): ProbeRefusal[] {
  if (result?.kind !== "refused") return [];

  return result.refusals.every((refusal) => given(refusal.input)) ? result.refusals : [];
}

/// The refusals of the command as it stands, by the slot that each names, or by `ACTING` for the
/// acting address.
export function typedRefusals(parsed: Parsed, context: CommandContext): ProbeRefusal[] {
  const [own] = wantedProbes(parsed, context);
  const result = own?.key.startsWith("typed ") === true ? context.probes.get(own.key) : undefined;

  const signers = signerInputs(parsed);
  const given = (input: string) => signers.has(input) || (parsed.values[input] ?? "") !== "";

  return settledRefusals(result, given).map((refusal) =>
    signers.has(refusal.input) ? { ...refusal, input: ACTING } : refusal
  );
}

/// Why a row's choice cannot work, from its probe, or null.
export function rowRefusal(
  parsed: Parsed,
  context: CommandContext,
  step: SlotStep,
  choice: string
): string | null {
  const result = context.probes.get(rowProbe(parsed, context, step, choice).key);

  const signers = signerInputs(parsed);
  const given = (input: string) =>
    input === step.key || signers.has(input) || (parsed.values[input] ?? "") !== "";

  return (
    settledRefusals(result, given).find((refusal) => refusal.input === step.key)?.message ?? null
  );
}
