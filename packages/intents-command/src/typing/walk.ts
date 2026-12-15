// A typing walk: a person writes one command key by key, as the wallet page takes the keys. Typed
// text goes in character by character, and the person rests after each space. A pick clicks a row
// of the list, and Tab takes what the page's Tab takes. Each step records what the person sees.

import { acceptedRow, replacedText } from "#/accept";
import type { CommandContext } from "#/context";
import type { CommandService } from "#/fill/service";
import { foldedFiller } from "#/fold";
import { FIRST, tabInsert } from "#/highlight";
import { isAddress } from "#/model/addresses";
import type { Placement } from "#/parse";
import { type PlanProblem, problemLines } from "#/problem-lines";
import { checked, isComplete } from "#/problems";
import { type Hint, hintAt, type Suggestion } from "#/suggest";
import { wordsOf } from "#/words";
import { type Preview, type Rest, Session } from "./session";
import {
  deadEnd,
  type Failure,
  hiddenBound,
  lostUnit,
  notActionable,
  offTrack,
  rawText,
  reached,
  refusedAll,
  silentEmpty,
  silentMissing,
  waitsUnreached,
  wrongKind,
} from "./verdicts";

export type Keystroke =
  /** Typed character by character. The person rests after each space and at the end. */
  | { type: string }
  /** Pasted at once, as a person pastes an address. */
  | { paste: string }
  /** A click on the row whose word or label starts with the text. */
  | { pick: string }
  | { tab: true }
  /** Backspace pressed this many times with the caret where it is. */
  | { erase: number };

export interface SeenProblem {
  line: string;
  /// "premature", "notActionable: <why>", or "shown".
  verdict: string;
}

export interface Step {
  key: string;
  text: string;
  rested: boolean;
  header: string | null;
  rows: string[];
  ghost: string;
  problems: SeenProblem[];
  reads: Partial<Rest> | null;
  preview: string;
}

export interface Walked {
  steps: Step[];
  failures: Failure[];
  text: string;
  preview: Preview;
}

/// The page shows at most this many rows of a step in a transcript.
const ROWS = 8;

function rowText(item: Suggestion): string {
  return item.detail === "" ? item.label : `${item.label} (${item.detail})`;
}

function planProblemOf(preview: Preview): PlanProblem {
  switch (preview.kind) {
    case "problem":
      return preview;
    case "failed":
      return { kind: "failed", message: preview.message };
    case "incomplete":
    case "planning":
    case "ready":
      return { kind: "none" };
  }
}

function previewText(preview: Preview): string {
  if (preview.kind === "problem") return `problem ${preview.key}: ${preview.message}`;
  return preview.kind === "failed" ? `failed: ${preview.message}` : preview.kind;
}

/// One person's walk through one command.
class Walker {
  text = "";
  caret = 0;
  readonly steps: Step[] = [];
  readonly failures: Failure[] = [];

  constructor(private readonly session: Session) {}

  get context(): CommandContext {
    return this.session.context;
  }

  hint(): Hint {
    return hintAt(this.text, this.caret, this.context);
  }

  async press(keystroke: Keystroke) {
    if ("type" in keystroke) {
      for (const character of keystroke.type) await this.typeCharacter(character);
      return;
    }

    if ("erase" in keystroke) {
      for (let count = 0; count < keystroke.erase && this.caret > 0; count += 1) {
        const text = this.text.slice(0, this.caret - 1) + this.text.slice(this.caret);
        this.place({ text, caret: this.caret - 1 });
        await this.observe("backspace", true);
      }
      return;
    }

    if ("paste" in keystroke) {
      this.place({
        text: this.text.slice(0, this.caret) + keystroke.paste + this.text.slice(this.caret),
        caret: this.caret + keystroke.paste.length,
      });
      await this.observe("paste", false);
      return;
    }

    const hint = this.hint();
    if ("tab" in keystroke) {
      const listShown = hint.header !== null;
      const insert = tabInsert({ hint, highlight: FIRST, listShown });
      if (insert !== undefined) this.place(replacedText(this.text, hint, insert));
      await this.observe("Tab", true);
      return;
    }

    const wanted = keystroke.pick.toLowerCase();
    const row = hint.items.find(
      (item) =>
        item.word.toLowerCase().startsWith(wanted) || item.label.toLowerCase().startsWith(wanted)
    );
    if (row === undefined) {
      this.fail("notOffered", `no row starts with "${keystroke.pick}" here`);
      for (const character of `${keystroke.pick} `) await this.typeCharacter(character);
      return;
    }

    const written = acceptedRow(this.text, hint, row.insert, this.context).placement;
    const added = wordsOf(written.text).filter((word) => !this.text.includes(word.value));
    const address = added.find((word) => isAddress(word.value));
    if (address !== undefined)
      this.fail("longAddress", `the ${row.label} row writes ${address.value}`);
    this.place(written);
    await this.observe(`pick ${keystroke.pick}`, true);
  }

  private async typeCharacter(character: string) {
    const text = this.text.slice(0, this.caret) + character + this.text.slice(this.caret);
    this.place(foldedFiller(text, this.caret + 1, this.context));
    await this.observe(character === " " ? "space" : character, character === " ");
  }

  place(placement: Placement) {
    this.text = placement.text;
    this.caret = placement.caret;
  }

  /// A failure counts once, at the first step that shows it.
  fail(kind: Failure["kind"], detail: string) {
    if (this.failures.some((known) => known.kind === kind && known.detail === detail)) return;

    this.failures.push({ kind, step: this.steps.length, detail });
  }

  async observe(key: string, rest: boolean) {
    this.session.typing(this.text);
    const reads = rest ? await this.session.rest(this.text) : null;
    if (reads?.placed != null) this.place(reads.placed);

    const hint = this.hint();
    const parsed = this.session.parsed(this.text);
    const typing = hint.active?.kind === "slot" ? hint.active.key : null;
    const lines = problemLines(parsed, this.context, planProblemOf(this.session.preview), typing);
    const problems = lines.map((line): SeenProblem => {
      const premature =
        line.key !== null &&
        (!reached(line.key, parsed, hint.active) || waitsUnreached(line.message, parsed));
      const why = notActionable(line.label, line.message);
      const verdict = premature ? "premature" : why === null ? "shown" : `notActionable: ${why}`;
      if (rest && premature) this.fail("premature", line.text);
      if (rest && why !== null) this.fail("notActionable", `${line.text} (${why})`);
      return { line: line.text, verdict };
    });

    const complete = parsed.action !== null && isComplete(checked(parsed, this.context));
    const atEnd = this.caret === this.text.length;
    const stuck = rest && atEnd && !complete ? deadEnd(hint, parsed) : null;
    if (stuck !== null) this.fail("deadEnd", stuck);
    const unitless = rest ? lostUnit(hint, parsed) : null;
    if (unitless !== null) this.fail("lostUnit", unitless);
    const all = rest ? refusedAll(hint, parsed) : null;
    if (all !== null) this.fail("misleadingHint", all);
    const aside = rest ? offTrack(hint, parsed) : null;
    if (aside !== null) this.fail("offTrack", aside);
    const empty = rest ? silentEmpty(hint, parsed) : null;
    if (empty !== null) this.fail("silentEmpty", empty);
    const kind = rest ? wrongKind(hint, parsed) : null;
    if (kind !== null) this.fail("wrongKind", kind);
    const bound = rest && atEnd && !complete ? hiddenBound(hint, parsed) : null;
    if (bound !== null) this.fail("hiddenBound", bound);
    const silent =
      rest && atEnd
        ? silentMissing(
            parsed,
            lines.map((line) => line.text)
          )
        : null;
    if (silent !== null) this.fail("silentMissing", silent);

    const read = [
      ...lines.map((line) => line.text),
      ...(hint.header === null ? [] : [`${hint.header.label}: ${hint.header.hint}`]),
      ...hint.items.map((item) => item.detail),
      ...(this.session.preview.kind === "problem" ? [this.session.preview.message] : []),
    ];
    const keys = (parsed.action?.definition.inputs ?? []).map((input) => input.name);
    const typed = wordsOf(this.text).map((word) => word.value);
    const texts = [
      ...read.map((text) => ({ text, why: rawText(text, keys) })),
      ...hint.items.map((item) => ({ text: item.label, why: rawText(item.label, keys, typed) })),
    ];
    for (const { text, why } of texts) if (why !== null) this.fail("rawText", `"${text}" ${why}`);

    this.steps.push({
      key,
      text: this.text,
      rested: rest,
      header: hint.header === null ? null : `${hint.header.label}: ${hint.header.hint}`,
      rows: hint.items.slice(0, ROWS).map(rowText),
      ghost: `${hint.completion}${hint.rest}`,
      problems,
      reads,
      preview: previewText(this.session.preview),
    });
  }
}

export interface WalkRun {
  keys: Keystroke[];
  /// The command that the keys must write.
  command: string;
  /// Values that the command must hold in its slots, by key, as the parse reads them.
  values?: Readonly<Record<string, string>>;
  /// Problem lines that some rest must show, each as the start of a line.
  shows?: readonly string[];
  context: CommandContext;
  service: CommandService;
  feePayer: string;
}

export async function walk(run: WalkRun): Promise<Walked> {
  const session = new Session(run.context, run.service, run.feePayer);
  const walker = new Walker(session);

  try {
    for (const keystroke of run.keys) await walker.press(keystroke);
  } catch (error) {
    walker.fail("crashed", error instanceof Error ? error.message : String(error));
  }

  if (walker.text.trim() !== run.command)
    walker.fail("wrongCommand", `the keys wrote "${walker.text.trim()}"`);
  if (session.preview.kind !== "ready") walker.fail("notPlanned", previewText(session.preview));

  const seen = walker.steps.flatMap((step) => (step.rested ? step.problems : []));
  const unseen = (run.shows ?? []).filter((line) => !seen.some((one) => one.line.startsWith(line)));
  for (const line of unseen) walker.fail("missingLine", `no rest shows "${line}"`);

  const held = session.parsed(walker.text).values;
  const misread = Object.entries(run.values ?? {}).filter(([key, value]) => held[key] !== value);
  if (misread.length > 0) walker.fail("wrongValues", `the slots hold ${JSON.stringify(held)}`);

  const ignored = session
    .parsed(walker.text)
    .roles.flatMap((role) => (role.kind === "extra" ? [role.word] : []));
  if (session.preview.kind === "ready" && ignored.length > 0)
    walker.fail("ignoredWords", `the plan leaves out "${ignored.join(" ")}"`);

  return {
    steps: walker.steps,
    failures: walker.failures,
    text: walker.text,
    preview: session.preview,
  };
}
