// Route selection (`DESIGN.md`, 4.21): with no `via`, no quote can read when no implementation, or
// several, apply. A route is an implementation that applies, with a listed choice of an open option
// where it needs one. The wallet quotes each route and writes the best one. The quotes are untrusted:
// the signed bound and the postconditions hold whatever the route.

import { isReadAmount } from "@intents/client/service";
import { choicesFor } from "#/choices";
import type { CommandContext } from "#/context";
import { type Action, implementationName } from "#/model/actions";
import { VIA } from "#/model/grammar";
import { unitsText } from "#/model/holdings";
import { type Input, roleOf } from "#/model/inputs";
import type { Parsed } from "#/parse";
import { quotedOptions } from "#/quotes";
import { type Fit, openOptions, type RouteOption } from "./fit";
import { type Matches, quotedCommand } from "./prepare";
import { quotedBy } from "./provenance";
import { unitMint } from "./quoted-mint";
import type { CommandService } from "./service";

/// A tier 2 route, such as a remote aggregator's, ranks first only when its quote beats the best
/// tier 1 quote by this many basis points.
const TIER_MARGIN_BPS = 10n;
const BPS = 10_000n;

export interface RouteFill {
  context: CommandContext;
  service: CommandService;
  feePayer: string;
}

/// `values` are what the route writes into the command. `units` is the bound's quote in base
/// units of `unit`: a mint, or `units` for a count without a mint.
/// `venue` says where an own input of the route came from: a listed choice, or the read of the
/// implementation. A route of an implementation without own inputs has none.
interface Route {
  values: Readonly<Record<string, string>>;
  venue: "listed" | "discovered" | "none";
  units: bigint;
  unit: string;
  /// The quote as the command takes it, and who quoted it.
  text: string;
  quotedBy: string;
  implementation: string;
  tier: 1 | 2;
}

/// Whether the wallet selects a route: `via` names none, and the matches found no implementation,
/// with an open option to try, or found several.
export function routable(parsed: Parsed, matches: Matches): boolean {
  const { action } = parsed;
  if (action === null || parsed.nested !== null || (parsed.values[VIA] ?? "") !== "") return false;

  const applied = matches.get(action.id);
  if (applied === undefined) return false;

  return applied.length > 1 || (applied.length === 0 && openOptions(parsed).length > 0);
}

/// The route that quotes best, written as a fit. Routes whose quotes cannot be compared are a
/// choice of `via` for the person.
export async function routesOf(parsed: Parsed, fill: RouteFill): Promise<Fit> {
  const { action } = parsed;
  if (action === null) return { kind: "none" };

  const commands = await routeCommands(action, parsed, fill);
  const quoted = await Promise.all(
    commands.map((command) => routeOf(action, parsed, command, fill))
  );
  const routes = listedFirst(quoted.filter((route) => route !== null));
  const implementations = new Set(commands.map((command) => command.values[VIA]));

  return rankedFit(action, routes, implementations.size > 1);
}

const withValue = (parsed: Parsed, key: string, value: string): Parsed => ({
  ...parsed,
  values: { ...parsed.values, [key]: value },
});

/// The words that `via` takes for an implementation, as its list writes them.
const viaKey = (id: string, action: Action) =>
  implementationName(id, action.id).replaceAll(" ", "-");

/// The command, and the command with each listed choice of its first open option, each with `via`
/// naming an implementation that applies to it. Then each implementation with each listed choice
/// of its own inputs that the command leaves out.
async function routeCommands(action: Action, parsed: Parsed, fill: RouteFill): Promise<Parsed[]> {
  const [option] = openOptions(parsed);
  const slot = { context: fill.context, action, values: parsed.values, acting: parsed.acting };
  const choices = option === undefined ? [] : choicesFor(option.slot, slot);
  const commands = [
    parsed,
    ...choices.map((choice) => withValue(parsed, option?.slot.key ?? "", choice.key)),
  ];

  const applied = await Promise.all(
    commands.map(async (command) => {
      const found = await quotedCommand(command, fill.context, fill.service, fill.feePayer);
      const ids =
        found.kind === "applied" ? [found.applied.chosen.id] : (found.matches.get(action.id) ?? []);
      return ids.map((id) => withValue(command, VIA, viaKey(id, action)));
    })
  );

  return [...applied.flat(), ...ownChoiceCommands(action, parsed, fill.context)];
}

/// Each offered implementation, with each listed choice of an own input of a label kind that the
/// command leaves out, such as each pool of the person's book for Orca.
function ownChoiceCommands(action: Action, parsed: Parsed, context: CommandContext): Parsed[] {
  const slot = { context, action, values: parsed.values, acting: parsed.acting };
  const implementations = context.offered.implementations.get(action.id) ?? [];

  return implementations.flatMap((implementation) =>
    (implementation.inputs ?? []).flatMap((input) => {
      const option = action.phrase.options.find((entry) => entry.slot.key === input.name);
      if (option === undefined || input.labelKind === undefined || parsed.values[input.name])
        return [];

      const routed = withValue(parsed, VIA, viaKey(implementation.id, action));
      return choicesFor(option.slot, slot).map((choice) =>
        withValue(routed, input.name, choice.key)
      );
    })
  );
}

/// A person's listed choice of an implementation's own input wins over the value that the
/// implementation's read discovers, so each implementation keeps only its listed routes when one
/// quotes.
function listedFirst(routes: Route[]): Route[] {
  const listed = new Set(
    routes.filter((route) => route.venue === "listed").map((route) => route.values[VIA])
  );
  return routes.filter((route) => route.venue !== "discovered" || !listed.has(route.values[VIA]));
}

/// The quoted bound of the command in base units, or `null` when its route does not apply or its
/// quote fails. A provider's signed transaction is tier 3, which the wallet never picks itself.
async function routeOf(
  action: Action,
  parsed: Parsed,
  command: Parsed,
  fill: RouteFill
): Promise<Route | null> {
  const bound = boundInput(action);
  const found = await quotedCommand(command, fill.context, fill.service, fill.feePayer);
  if (bound === null || found.kind === "problem") return null;

  const { chosen, reads } = found.applied;
  const pending = reads.find((read) => read.read.name === bound.read);
  if (pending === undefined || chosen.recipe === "remote transaction") return null;

  const answer = await fill.service.read(pending.body).catch(() => null);
  const known = { read: bound.read, inputs: found.applied.inputs, outputs: answer?.outputs ?? {} };
  const mint = bound.amount ? unitMint(bound.input, known, action.definition) : null;
  const quoted = await unitsOf(known.outputs[bound.output], bound.amount, mint, fill.service);
  if (quoted === null) return null;

  const values = Object.fromEntries(
    Object.entries(command.values).filter(([key, value]) => parsed.values[key] !== value)
  );
  const own = (fill.context.offered.implementations.get(action.id) ?? [])
    .filter((entry) => entry.id === chosen.id)
    .flatMap((entry) => entry.inputs ?? []);
  const typedOwn = own.some((input) => (command.values[input.name] ?? "") !== "");
  const venue = own.length === 0 ? "none" : typedOwn ? "listed" : "discovered";
  return {
    values,
    venue,
    ...quoted,
    quotedBy: quotedBy(pending, action, fill.context.offered),
    implementation: implementationName(chosen.id, action.id),
    tier: chosen.recipe === "remote" ? 2 : 1,
  };
}

/// The bound that ranks routes: the one that the person states, a read suggests, and the interface
/// ranks. Without one, the first such bound, which ranks nothing.
function boundInput(action: Action): BoundInput | null {
  const bounds = quotedOptions(action).flatMap((option) => {
    const input = action.definition.inputs.find((entry) => entry.name === option.slot.key);
    const role = input === undefined ? null : roleOf(input);
    if (input === undefined || role?.kind !== "read") return [];

    const amount = option.slot.type.kind === "amount";
    const words = option.words.join(" ");
    const rank = input.rank ?? null;
    return [{ input, read: role.read, output: role.output, amount, words, rank }];
  });

  return bounds.find((bound) => bound.rank !== null) ?? bounds[0] ?? null;
}

type Rank = "higher" | "lower";

/// `amount` says the command takes the bound as a decimal of its mint. `rank` is the interface's.
interface BoundInput {
  input: Input;
  read: string;
  output: string;
  amount: boolean;
  words: string;
  rank: Rank | null;
}

/// A quote reports an amount with its decimals, or base units alone. Base units of a mint whose
/// decimals are unknown give no quote, because the command would then state a wrong amount.
async function unitsOf(
  value: unknown,
  amount: boolean,
  mint: string | null,
  service: CommandService
): Promise<Pick<Route, "units" | "unit" | "text"> | null> {
  if (isReadAmount(value)) {
    const units = BigInt(value.amount);
    const text = amount ? unitsText(units, value.decimals) : value.amount;
    return { units, unit: value.mint, text };
  }

  if (typeof value !== "string" || !/^\d+$/.test(value)) return null;
  if (!amount) return { units: BigInt(value), unit: "units", text: value };

  const decimals = mint === null ? null : await service.mintDecimals(mint).catch(() => null);
  if (mint === null || decimals === null) return null;

  return { units: BigInt(value), unit: mint, text: unitsText(BigInt(value), decimals) };
}

/// The routes as one fit: the best first, when the interface ranks the bound and every quote is in
/// one unit. One route needs no rank. Otherwise no route is written, and the person picks one.
function rankedFit(action: Action, routes: Route[], namesVia: boolean): Fit {
  const [first, second] = routes;
  if (first === undefined) return { kind: "none" };

  const bound = boundInput(action);
  const rank = bound?.rank ?? null;
  const comparable = routes.every((route) => route.unit === first.unit);
  const ranked = rank !== null && comparable ? bestRoute(routes, rank) : null;
  const best = second === undefined ? first : ranked;
  const rest = routes.filter((route) => route !== best);
  const ordered = ranked === null || rank === null ? routes : [ranked, ...byQuote(rest, rank)];
  const options = ordered.map((route) => optionOf(route, namesVia));
  const rule =
    ranked !== null && rank !== null
      ? `Ranked by the ${RANK_WORDS[rank]} ${bound?.words}.`
      : best === null
        ? null
        : "Only one route has a quote.";

  return {
    kind: "route",
    values: best === null ? {} : writtenValues(best, namesVia),
    bound: bound?.input.name ?? "",
    options,
    rule,
  };
}

/// The routes in the bound's rank: the most first for `higher`, the least first for `lower`.
function byQuote(routes: Route[], rank: Rank): Route[] {
  const sign = rank === "higher" ? -1 : 1;
  const compare = (left: Route, right: Route) =>
    left.units === right.units ? 0 : left.units < right.units ? -sign : sign;

  return [...routes].sort(compare);
}

const RANK_WORDS: Record<Rank, string> = { higher: "highest", lower: "lowest" };

function optionOf(route: Route, namesVia: boolean): RouteOption {
  return {
    values: writtenValues(route, namesVia),
    quote: route.text,
    quotedBy: route.quotedBy,
    implementation: route.implementation,
    tier: route.tier,
  };
}

/// `higher` ranks the most first, as a swap's least output. `lower` ranks the least first, as a
/// mint's most cost. A tier 2 route needs the margin over the best tier 1 route.
function bestRoute(routes: Route[], rank: Rank): Route | null {
  const better = (left: Route, right: Route) =>
    rank === "higher" ? left.units > right.units : left.units < right.units;
  const bestOf = (tier: 1 | 2) =>
    routes
      .filter((route) => route.tier === tier)
      .reduce<Route | null>(
        (best, route) => (best === null || better(route, best) ? route : best),
        null
      );

  const [first, second] = [bestOf(1), bestOf(2)];
  if (first === null || second === null) return first ?? second;

  const margin = (first.units * TIER_MARGIN_BPS) / BPS;
  const beats =
    rank === "higher" ? second.units > first.units + margin : second.units + margin < first.units;
  return beats ? second : first;
}

function writtenValues(route: Route, namesVia: boolean): Readonly<Record<string, string>> {
  if (namesVia) return route.values;

  return Object.fromEntries(Object.entries(route.values).filter(([key]) => key !== VIA));
}
