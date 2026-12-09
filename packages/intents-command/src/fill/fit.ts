// An optional input that the wallet fills by itself, when no implementation applies to a whole
// command. A choice of the input fits when an implementation applies with it and each of its reads
// answers. The wallet tries each open option in template order and stops at the first that has a
// fitting choice. One choice fills the option. Several mark its list, and the wallet picks none.

import { choicesFor, type SlotContext } from "#/choices";
import type { CommandContext } from "#/context";
import { optionPlacement, valuesPlacement } from "#/jump";
import { type OptionStep, VIA } from "#/model/grammar";
import { roleOf } from "#/model/inputs";
import type { Parsed, Placement } from "#/parse";
import { type Applied, appliedCommand, type Matches, type Preparation } from "./prepare";
import type { CommandService } from "./service";

/// `key` is the option's slot. `values` are the keys of the choices that fit, in list order. A
/// `route` writes the `values` of its best option, or none when `rule` is null and the routes do
/// not rank. `bound` is the key of the bound that each option quotes.
export type Fit =
  | { kind: "none" }
  | { kind: "one"; key: string; value: string }
  | { kind: "several"; key: string; values: string[] }
  | {
      kind: "route";
      values: Readonly<Record<string, string>>;
      bound: string;
      options: RouteOption[];
      rule: string | null;
    };

/// A route that the list shows: what it writes, its quote of the bound, and who quoted it.
export interface RouteOption {
  values: Readonly<Record<string, string>>;
  quote: string;
  quotedBy: string;
  implementation: string;
  tier: 1 | 2;
}

export interface FitProblem {
  key: string;
  message: string;
}

/// The optional inputs that the command leaves out and that take a choice of a label kind. An input
/// without a label kind takes any contact, so the wallet never tries it.
export function openOptions(parsed: Parsed): OptionStep[] {
  const { action } = parsed;
  if (action === null || parsed.nested !== null) return [];

  return action.phrase.options.filter((option) => {
    const input = action.definition.inputs.find((entry) => entry.name === option.slot.key);
    const role = input === undefined ? null : roleOf(input);
    return (
      role?.kind === "option" &&
      role.fallback === null &&
      option.slot.type.labelKind !== null &&
      !(option.slot.key in parsed.values)
    );
  });
}

/// Whether the wallet tries the open options: no implementation applies to the command as it is.
export function needsFit(parsed: Parsed, preparation: Preparation): boolean {
  return preparation.kind === "problem" && noneApplies(parsed, preparation.matches);
}

/// The matches found no implementation that applies, and the command leaves out an open option.
export function noneApplies(parsed: Parsed, matches: Matches): boolean {
  const applied = parsed.action === null ? undefined : matches.get(parsed.action.id);
  return applied?.length === 0 && openOptions(parsed).length > 0;
}

const withValue = (parsed: Parsed, key: string, value: string): Parsed => ({
  ...parsed,
  values: { ...parsed.values, [key]: value },
});

/// Whether every read answers. Each read is sent before any answer is awaited, so the reads that
/// callers start in one task go in one `POST /v1/reads`.
function answers(applied: Applied | null, service: CommandService): Promise<boolean> {
  if (applied === null) return Promise.resolve(false);

  const sent = applied.reads.map((pending) => service.read(pending.body));
  return Promise.all(sent).then(
    () => true,
    () => false
  );
}

/// Whether a whole command fits: an implementation applies to it, and each of its reads answers.
export async function commandFits(
  parsed: Parsed,
  context: CommandContext,
  service: CommandService,
  feePayer: string
): Promise<boolean> {
  return answers(await appliedCommand(parsed, context, service, feePayer), service);
}

/// The keys of the option's choices that fit: one `matches` call for each choice, then one batch for
/// the reads of every choice that applies.
async function fittingChoices(
  parsed: Parsed,
  option: OptionStep,
  slot: SlotContext,
  service: CommandService,
  feePayer: string
): Promise<string[]> {
  const choices = choicesFor(option.slot, slot);
  const applied = await Promise.all(
    choices.map((choice) =>
      appliedCommand(
        withValue(parsed, option.slot.key, choice.key),
        slot.context,
        service,
        feePayer
      )
    )
  );

  const works = await Promise.all(applied.map((one) => answers(one, service)));

  return choices.filter((_, at) => works[at] === true).map((choice) => choice.key);
}

export async function fitOf(
  parsed: Parsed,
  context: CommandContext,
  service: CommandService,
  feePayer: string
): Promise<Fit> {
  const { action } = parsed;
  if (action === null) return { kind: "none" };

  const slot: SlotContext = { context, action, values: parsed.values, acting: parsed.acting };
  for (const option of openOptions(parsed)) {
    const values = await fittingChoices(parsed, option, slot, service, feePayer);
    const [only, second] = values;
    if (only !== undefined && second === undefined)
      return { kind: "one", key: option.slot.key, value: only };

    if (only !== undefined) return { kind: "several", key: option.slot.key, values };
  }

  return { kind: "none" };
}

/// The command with the fit written in: the one choice in its option, or the option opened so that
/// its list shows. A click writes a command the same way.
export function fitPlacement(parsed: Parsed, fit: Fit, context: CommandContext): Placement | null {
  const { action } = parsed;
  if (action === null) return null;

  switch (fit.kind) {
    case "none":
      return null;
    case "one":
      return spacedAtEnd(
        valuesPlacement(action, withValue(parsed, fit.key, fit.value).values, fit.key, context)
      );
    case "several":
      return optionPlacement(parsed, fit.key, context);
    case "route": {
      if (fit.rule === null) return optionPlacement(parsed, VIA, context);

      const values = { ...parsed.values, ...fit.values };
      const filled = Object.keys(fit.values).at(-1) ?? VIA;
      return spacedAtEnd(valuesPlacement(action, values, filled, context));
    }
  }
}

/// A fit that ends the command ends it with a space, as a typed value does, so the list moves on to
/// what the command still needs.
function spacedAtEnd(placement: Placement | null): Placement | null {
  if (placement === null || placement.caret !== placement.text.length) return placement;
  if (/\s$/.test(placement.text)) return placement;

  const text = `${placement.text} `;
  return { ...placement, text, caret: text.length };
}

type RouteFit = Extract<Fit, { kind: "route" }>;

/// The keys that a route writes: `via`, each option's choice, and the bound.
function routeKeys(fit: RouteFit): Set<string> {
  return new Set([VIA, fit.bound, ...fit.options.flatMap((option) => Object.keys(option.values))]);
}

/// The command with another route of the list written in: its values and its quote of the bound.
export function routeOptionPlacement(
  parsed: Parsed,
  fit: RouteFit,
  option: RouteOption,
  context: CommandContext
): Placement | null {
  const { action } = parsed;
  if (action === null) return null;

  const keys = routeKeys(fit);
  const kept = Object.entries(parsed.values).filter(([key]) => !keys.has(key));
  const values = { ...Object.fromEntries(kept), ...option.values, [fit.bound]: option.quote };
  return valuesPlacement(action, values, fit.bound, context);
}

/// What the routes of a fit were quoted for: the command without the values that a route writes.
/// The list of routes shows while the command keeps this base.
export function routeBase(parsed: Parsed, fit: RouteFit): string {
  const keys = routeKeys(fit);
  const kept = Object.entries(parsed.values).filter(
    ([key, value]) => !keys.has(key) && value !== ""
  );
  return JSON.stringify([
    parsed.action?.id ?? null,
    Object.fromEntries(kept),
    parsed.acting.address,
  ]);
}

export const NO_FITS: CommandContext["fits"] = new Map();

/// The keys of the choices that fit, by the option's slot, as the command's context holds them.
export function fitsOf(fit: Fit | undefined): CommandContext["fits"] {
  switch (fit?.kind) {
    case undefined:
    case "none":
      return NO_FITS;
    case "one":
      return new Map([[fit.key, [fit.value]]]);
    case "several":
      return new Map([[fit.key, fit.values]]);
    case "route":
      return new Map(Object.entries(fit.values).map(([key, value]) => [key, [value]]));
  }
}

/// Several choices that fit ask the person to pick one. No choice that fits names the option that
/// the person must state. One choice that fits is written into the command, so the problem stays.
export function problemAfterFit(parsed: Parsed, fit: Fit, problem: FitProblem): FitProblem {
  return fit.kind === "one" || fit.kind === "route"
    ? problem
    : (fitProblem(parsed, fit) ?? problem);
}

/// What the person does about a fit, keyed by its option. `null` when the command has no open option.
export function fitProblem(parsed: Parsed, fit: Fit): FitProblem | null {
  if (fit.kind === "route") return routeProblem(parsed, fit);

  const key = fit.kind === "none" ? openOptions(parsed)[0]?.slot.key : fit.key;
  const option = parsed.action?.phrase.options.find((entry) => entry.slot.key === key);
  if (key === undefined || option === undefined) return null;

  const words = option.words.join(" ");
  switch (fit.kind) {
    case "none":
      return {
        key,
        message: `No implementation applies without a ${words}, and no listed ${words} fits these values. Enter a ${words} address.`,
      };
    case "one":
      return { key, message: `The listed ${words} ${fit.value} fits these values. Pick it.` };
    case "several":
      return { key, message: `${fit.values.length} choices of ${words} fit. Pick one.` };
  }
}

function routeProblem(parsed: Parsed, fit: Extract<Fit, { kind: "route" }>): FitProblem {
  const options = parsed.action?.phrase.options ?? [];
  const written = Object.entries(fit.values).map(([key, value]) => {
    const option = options.find((entry) => entry.slot.key === key);
    return `${option?.words.join(" ") ?? key} ${value}`;
  });
  const route = written.join(" ");
  const count = fit.options.length;
  const message =
    fit.rule === null
      ? `${count} routes fit, and their quotes do not rank. Pick one with via.`
      : count > 1
        ? `Of ${count} routes that fit, ${route} quotes best. Pick it.`
        : `The route ${route} fits these values. Pick it.`;

  return { key: Object.keys(fit.values).at(-1) ?? VIA, message };
}
