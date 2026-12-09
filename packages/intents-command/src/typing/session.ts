// The wallet page's loop around the box, without the page. When the person rests, it reads the
// lookups and quotes that the command wants, plans a complete command, and tries the open options
// when no implementation applies. Each answer goes back into the context, as `useCommand` keeps it.
// While the person types, the last answers stay.

import type { CommandContext } from "#/context";
import { type Fit, fitOf, fitPlacement, fitsOf, NO_FITS, needsFit } from "#/fill/fit";
import { lookupsOf, lookupsWanted } from "#/fill/lookup-reads";
import { type Preparation, prepare } from "#/fill/prepare";
import { probesOf, probesWanted } from "#/fill/probe-reads";
import { quotedFit, quotesOf, quotesWanted } from "#/fill/quote-reads";
import type { CommandService } from "#/fill/service";
import { lookupKey, NO_LOOKUPS } from "#/lookups";
import { type Parsed, type Placement, parse } from "#/parse";
import { checked, isComplete } from "#/problems";
import { NO_QUOTES, quoteKey } from "#/quotes";
import { wordsOf } from "#/words";

/// What the page shows under the box, as its `Preview` names it, without the service's plan.
export type Preview =
  | { kind: "incomplete" }
  | { kind: "planning" }
  | { kind: "problem"; key: string; message: string }
  | { kind: "failed"; message: string }
  | { kind: "ready"; intent: unknown };

/// The reads that one rest sent, and what each found.
export interface Rest {
  lookups: string | null;
  quotes: Record<string, string> | null;
  plan: string | null;
  /// How many probe results the cache holds after the rest.
  probes: number | null;
  fit: Fit | null;
  /// The command that the wallet wrote for a fit of one choice.
  placed: Placement | null;
}

/// The page settles in a few rounds, because a lookup can make the quotes wanted, and a quote can
/// make the command complete.
const ROUNDS = 4;

export class Session {
  context: CommandContext;
  preview: Preview = { kind: "incomplete" };
  private planned: string | null = null;
  private placedFits = new Set<string>();

  constructor(
    base: CommandContext,
    private readonly service: CommandService,
    private readonly feePayer: string
  ) {
    this.context = base;
  }

  parsed(text: string): Parsed {
    return parse(wordsOf(text), this.context);
  }

  /// The state while the person types: the last answers stay until the next ones load.
  typing(text: string) {
    const parsed = this.parsed(text);
    const complete = parsed.action !== null && isComplete(checked(parsed, this.context));
    if (!quotesWanted(parsed, this.context)) this.context = { ...this.context, quotes: NO_QUOTES };
    if (!lookupsWanted(parsed, this.context))
      this.context = { ...this.context, lookups: NO_LOOKUPS };
    if (fingerprint(parsed) !== this.planned) {
      this.context = { ...this.context, matches: new Map(), fits: NO_FITS };
      this.preview = complete ? { kind: "planning" } : { kind: "incomplete" };
    }
  }

  /// The person rests on `text`. Each read that the command wants runs once.
  async rest(text: string): Promise<Rest> {
    const rest: Rest = {
      lookups: null,
      quotes: null,
      plan: null,
      probes: null,
      fit: null,
      placed: null,
    };
    for (let round = 0; round < ROUNDS; round += 1) {
      const changed = await this.round(this.parsed(text), rest);
      if (!changed) break;
    }

    return rest;
  }

  private async round(parsed: Parsed, rest: Rest): Promise<boolean> {
    const { action, values, acting } = parsed;
    const lookupCommand = lookupKey(action, values, acting.address);
    if (lookupsWanted(parsed, this.context) && this.context.lookups.command !== lookupCommand) {
      const lookups = await lookupsOf(parsed, this.context, this.service, this.feePayer);
      this.context = { ...this.context, lookups };
      rest.lookups = lookups.state.kind === "found" ? "found" : `failed: ${lookups.state.message}`;
      return true;
    }

    const quoteCommand = quoteKey(action, values, acting.address);
    if (quotesWanted(parsed, this.context) && this.context.quotes.command !== quoteCommand) {
      const quotes = await quotesOf(parsed, this.context, this.service, this.feePayer);
      this.context = { ...this.context, quotes };
      rest.quotes = Object.fromEntries(
        [...quotes.inputs].map(([key, quote]) => [
          key,
          quote.kind === "quoted" ? `quoted ${quote.text}` : `failed: ${quote.message}`,
        ])
      );
      this.placeQuotedFit(parsed, rest);
      return true;
    }

    if (probesWanted(parsed, this.context)) {
      const probes = await probesOf(parsed, this.context, this.service, this.feePayer);
      this.context = { ...this.context, probes };
      rest.probes = probes.size;
      return true;
    }

    return this.plan(parsed, rest);
  }

  /// The page takes the fit that the quotes found while no plan can run, as `useFlow` does.
  private placeQuotedFit(parsed: Parsed, rest: Rest) {
    const fit = quotedFit(parsed, this.context.quotes);
    const key = fingerprint(parsed);
    if (fit === undefined) return;

    rest.fit = fit;
    this.context = { ...this.context, fits: fitsOf(fit) };
    if (this.placedFits.has(key)) return;

    this.placedFits.add(key);
    rest.placed = fitPlacement(parsed, fit, this.context);
  }

  private async plan(parsed: Parsed, rest: Rest): Promise<boolean> {
    const complete = parsed.action !== null && isComplete(checked(parsed, this.context));
    if (!complete) {
      this.preview = { kind: "incomplete" };
      return false;
    }

    const key = fingerprint(parsed);
    if (this.planned === key) return false;

    this.planned = key;
    // The page shows a service error as a failed preview, so the walk does too.
    const preparation = await prepare(parsed, this.context, this.service, this.feePayer).catch(
      (error: unknown) => (error instanceof Error ? error : new Error(String(error)))
    );
    if (preparation instanceof Error) {
      this.preview = { kind: "failed", message: preparation.message };
      rest.plan = `failed: ${preparation.message}`;
      return false;
    }

    this.context = { ...this.context, matches: preparation.matches };
    rest.plan =
      preparation.kind === "ready" ? "ready" : `problem ${preparation.key}: ${preparation.message}`;
    this.preview = previewOf(preparation);
    if (!needsFit(parsed, preparation)) return true;

    const fit = await fitOf(parsed, this.context, this.service, this.feePayer);
    rest.fit = fit;
    this.context = { ...this.context, fits: fitsOf(fit) };
    if (!this.placedFits.has(key)) {
      this.placedFits.add(key);
      rest.placed = fitPlacement(parsed, fit, this.context);
    }

    return true;
  }
}

function previewOf(preparation: Preparation): Preview {
  return preparation.kind === "ready"
    ? { kind: "ready", intent: preparation.prepared.intent }
    : { kind: "problem", key: preparation.key, message: preparation.message };
}

/// What picks the plan, as the page's `fingerprint` keys it.
function fingerprint(parsed: Parsed): string {
  const nested: string | null = parsed.nested === null ? null : fingerprint(parsed.nested.parsed);
  return JSON.stringify([parsed.action?.id ?? null, parsed.values, nested, parsed.acting.address]);
}
