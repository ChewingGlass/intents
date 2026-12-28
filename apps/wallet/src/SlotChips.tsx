// The command's slots in order, each with what the command fills it with, the problems by slot, and
// what Enter does now. The caret's slot is marked, so it is clear which value the list offers. A
// click on a slot moves the caret there, so the slots fill in any order.

import { choicesFor, resolvedValue } from "@intents/command/choices";
import type { CommandContext } from "@intents/command/context";
import { type PendingInput, pendingInputs } from "@intents/command/fill/pending-inputs";
import { isAddress } from "@intents/command/model/addresses";
import type { SlotStep } from "@intents/command/model/grammar";
import type { Parsed, Placement, Role } from "@intents/command/parse";
import { type PlanProblem, problemLines } from "@intents/command/problem-lines";
import { checked } from "@intents/command/problems";
import { quoteLines } from "@intents/command/quote-lines";
import { Spinner } from "@solana/ui/spinner";

import type { WalletState } from "@/data";
import { nameText, shownName } from "@/names";
import type { Flow } from "./Flow";
import { type PlacedRoute, RouteList } from "./RouteList";
import { ExplorerLinks } from "./TransactionFailure";

interface Chip {
  key: string;
  label: string;
  value: string;
}

const shortened = (value: string) =>
  value.length > 20 && !/\s/.test(value) ? `${value.slice(0, 4)}…${value.slice(-4)}` : value;

/// A value that names an address shows as the page names the address. Any other value shows as the
/// command holds it.
function shownValue(step: SlotStep, parsed: Parsed, context: CommandContext<WalletState>): string {
  const value = parsed.values[step.key] ?? "";
  if (parsed.action === null || value === "") return value;

  const slot = { context, action: parsed.action, values: parsed.values, acting: parsed.acting };
  const address = resolvedValue(choicesFor(step, slot), value);
  return isAddress(address)
    ? nameText(shownName(address, context.wallet, parsed.acting.holdings))
    : value;
}

/// The chips of a command and its nested command. A nested chip's key is `<intent key>/<key>`.
function chipsOf(parsed: Parsed, context: CommandContext<WalletState>, prefix: string): Chip[] {
  const { action } = parsed;
  if (action === null) return [];

  const chip = (step: SlotStep, label: string): Chip => ({
    key: `${prefix}${step.key}`,
    label,
    value: shownValue(step, parsed, context),
  });
  const steps = action.phrase.steps.flatMap((step): Chip[] => {
    if (step.kind !== "slot") return [];
    if (step.type.kind !== "intent" || parsed.nested === null)
      return [chip(step, step.label.toLowerCase())];

    const nested = parsed.nested.parsed;
    const verb = {
      key: `${prefix}${step.key}`,
      label: step.label.toLowerCase(),
      value: nested.action?.phrase.verb ?? "",
    };
    return [verb, ...chipsOf(nested, context, `${prefix}${step.key}/`)];
  });
  const options = action.phrase.options
    .filter((option) => option.slot.key in parsed.values)
    .map((option) => {
      const shown = chip(option.slot, option.words.join(" "));
      return { ...shown, value: shown.value || "none" };
    });

  return [...steps, ...options];
}

function ChipItem(props: {
  chip: Chip;
  active: boolean;
  problem: boolean;
  onJump: (() => void) | null;
}) {
  const { chip } = props;
  const tone = props.active
    ? "border-brand bg-brand-subtle"
    : chip.value === ""
      ? "border-dashed border-default"
      : props.problem
        ? "border-danger"
        : "border-default";
  const body = (
    <>
      <span className="text-subtle">{chip.label}</span>
      {chip.value !== "" && <span className="truncate text-strong">{shortened(chip.value)}</span>}
    </>
  );
  const shape = `inline-flex max-w-full items-baseline gap-1 rounded-full border px-2 py-0.5 type-body-xs ${tone}`;

  return (
    <li aria-current={props.active ? "step" : undefined} className="max-w-full">
      {props.onJump === null ? (
        <span className={shape}>{body}</span>
      ) : (
        <button
          type="button"
          className={`cursor-pointer hover:border-default-hover focus-visible:focus-ring outline-none ${shape}`}
          onMouseDown={(event) => event.preventDefault()}
          onClick={props.onJump}
        >
          {body}
        </button>
      )}
    </li>
  );
}

/// An input that a read fills, in the place where its value shows once the read answers.
function PendingChip(props: { input: PendingInput }) {
  return (
    <li aria-busy="true" className="max-w-full">
      <span className="inline-flex max-w-full items-center gap-1 rounded-full border border-dashed border-default px-2 py-0.5 type-body-xs text-subtle">
        <Spinner aria-hidden />
        {props.input.label}
      </span>
    </li>
  );
}

/// What Enter does now, or what the signing waits for.
function Status(props: { flow: Flow; wallet: string; complete: boolean }) {
  const { phase, preview } = props.flow;
  const line = (spin: boolean, text: string) => (
    <span role="status" className="ms-auto flex items-center gap-xs type-body-xs text-brand">
      {spin && <Spinner aria-hidden />}
      {text}
    </span>
  );

  switch (phase) {
    case "signing":
      return line(true, `Waiting for ${props.wallet}…`);
    case "landing":
      return line(true, "Landing on devnet…");
    case "done":
      return line(false, "Landed");
    case "draft":
      if (preview.kind === "ready") return line(false, "Press Enter to sign");
      if (props.complete && preview.kind === "planning") return line(true, "Planning the text…");
      return line(false, "Tab completes");
  }
}

/// The plan's problem, as the problem lines show it.
function planProblem(flow: Flow): PlanProblem {
  const { preview } = flow;
  switch (preview.kind) {
    case "problem":
      return { kind: "problem", key: preview.key, message: preview.message };
    case "failed":
      return { kind: "failed", message: preview.message };
    case "incomplete":
    case "planning":
      return { kind: "none" };
    case "ready":
      return flow.signingFailure === null
        ? { kind: "none" }
        : { kind: "failed", message: flow.signingFailure };
  }
}

/// `onJump` moves the caret to a slot. A nested command's slots show only, because the box does not
/// write a nested command again.
export function SlotChips(props: {
  parsed: Parsed;
  context: CommandContext<WalletState>;
  flow: Flow;
  /// The command's step in the plan, which each problem names, or `null` for a plan of one command.
  stepNumber: number | null;
  active: Role | null;
  route: PlacedRoute | null;
  onPlace: (placement: Placement) => void;
  onJump: (key: string) => void;
}) {
  const { action } = props.parsed;
  if (action === null) return null;

  const draft = props.flow.phase === "draft";
  const result = checked(props.parsed, props.context);
  const typing = props.active?.kind === "slot" ? props.active.key : null;
  const step = props.stepNumber === null ? "" : `Step ${props.stepNumber} · `;
  const problems = draft
    ? problemLines(props.parsed, props.context, planProblem(props.flow), typing).map(
        (line) => `${step}${line.text}`
      )
    : [];
  const activeKey = props.active?.kind === "slot" ? props.active.key : null;
  const jumps = draft && props.parsed.nested === null;
  const quoted = draft ? quoteLines(props.parsed, props.context) : [];
  const pending = draft ? pendingInputs(props.parsed, props.context) : [];

  return (
    <div className="flex flex-col gap-2xs px-xs">
      <div className="flex flex-wrap items-center gap-x-md gap-y-2xs">
        <ul className="flex min-w-0 flex-wrap items-center gap-2xs" aria-label="Slots">
          <li className="inline-flex items-center rounded-full bg-inverse px-2 py-0.5 type-body-xs-strong text-inverse-strong">
            {action.phrase.verb}
          </li>
          {chipsOf(props.parsed, props.context, "").map((chip) => (
            <ChipItem
              key={chip.key}
              chip={chip}
              active={chip.key === activeKey}
              problem={chip.key in result.problems}
              onJump={jumps ? () => props.onJump(chip.key) : null}
            />
          ))}
          {pending.map((input) => (
            <PendingChip key={input.key} input={input} />
          ))}
        </ul>
        <Status
          flow={props.flow}
          wallet={props.context.wallet.ownerWallet}
          complete={result.missing.length === 0}
        />
      </div>
      {problems.length > 0 && (
        <ul
          className="flex flex-col whitespace-pre-line type-body-xs text-danger"
          aria-live="polite"
        >
          {problems.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      )}
      {quoted.length > 0 && (
        <ul className="flex flex-col type-body-xs text-subtle" aria-label="Quotes">
          {quoted.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      )}
      {draft && (
        <RouteList
          route={props.route}
          parsed={props.parsed}
          context={props.context}
          onPlace={props.onPlace}
        />
      )}
      {draft && props.flow.preview.kind === "failed" && (
        <ExplorerLinks links={props.flow.preview.links} />
      )}
    </div>
  );
}
