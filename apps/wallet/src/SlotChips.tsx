// The command's slots in order, each with what the command fills it with, the problems by slot, and
// what Enter does now. The caret's slot is marked, so it is clear which value the list offers.

import { Spinner } from "@solana/ui/spinner";

import type { CommandContext } from "@/command/context";
import type { Parsed, Role } from "@/command/parse";
import { checked } from "@/command/problems";
import type { SlotStep } from "@/model/grammar";
import type { Flow } from "./Flow";

interface Chip {
  key: string;
  label: string;
  value: string;
}

const shortened = (value: string) =>
  value.length > 20 && !/\s/.test(value) ? `${value.slice(0, 4)}…${value.slice(-4)}` : value;

/// The chips of a command and its nested command. A nested chip's key is `<intent key>/<key>`.
function chipsOf(parsed: Parsed, prefix: string): Chip[] {
  const { action } = parsed;
  if (action === null) return [];

  const chip = (step: SlotStep, label: string): Chip => ({
    key: `${prefix}${step.key}`,
    label,
    value: parsed.values[step.key] ?? "",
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
    return [verb, ...chipsOf(nested, `${prefix}${step.key}/`)];
  });
  const options = action.phrase.options
    .filter((option) => option.slot.key in parsed.values)
    .map((option) => ({
      ...chip(option.slot, option.words.join(" ")),
      value: parsed.values[option.slot.key] || "none",
    }));

  return [...steps, ...options];
}

function ChipItem(props: { chip: Chip; active: boolean; problem: boolean }) {
  const { chip } = props;
  const tone = props.active
    ? "border-brand bg-brand-subtle"
    : chip.value === ""
      ? "border-dashed border-default"
      : props.problem
        ? "border-danger"
        : "border-default";

  return (
    <li
      aria-current={props.active ? "step" : undefined}
      className={`inline-flex max-w-full items-baseline gap-1 rounded-full border px-2 py-px type-body-xs ${tone}`}
    >
      <span className="text-subtle">{chip.label}</span>
      {chip.value !== "" && <span className="truncate text-strong">{shortened(chip.value)}</span>}
    </li>
  );
}

/// What Enter does now, or what the signing waits for.
function Status(props: { flow: Flow; wallet: string; complete: boolean }) {
  const { phase, preview } = props.flow;
  const line = (spin: boolean, text: string, tone = "text-subtle") => (
    <span role="status" className={`flex items-center gap-xs type-body-xs ${tone}`}>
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
      return line(false, "Landed. Press Enter or Esc for the next command", "text-strong");
    case "draft":
      if (preview.kind === "ready") return line(false, "Press Enter to sign", "text-brand");
      if (props.complete && preview.kind === "planning") return line(true, "Planning the text…");
      return null;
  }
}

/// Each problem, named by its slot. The slot at the caret shows its problem only once it is left.
function problemLines(
  parsed: Parsed,
  context: CommandContext,
  flow: Flow,
  active: Role | null
): string[] {
  const chips = chipsOf(parsed, "");
  const label = (key: string) =>
    chips.find((chip) => chip.key === key)?.label ?? key.replace(/^@/, "");
  const typing = active?.kind === "slot" ? active.key : null;
  const typed = Object.entries(checked(parsed, context).problems)
    .filter(([key]) => key !== typing)
    .map(([key, problem]) => `${label(key)}: ${problem}`);
  const { preview } = flow;
  const service =
    preview.kind === "problem"
      ? [`${label(preview.key)}: ${preview.message}`]
      : preview.kind === "failed"
        ? [preview.message]
        : [];

  return [...new Set([...typed, ...service])];
}

export function SlotChips(props: {
  parsed: Parsed;
  context: CommandContext;
  flow: Flow;
  active: Role | null;
}) {
  const { action } = props.parsed;
  const draft = props.flow.phase === "draft";
  if (action === null)
    return <span className="type-body-xs text-subtle">Start with an action</span>;

  const result = checked(props.parsed, props.context);
  const problems = draft ? problemLines(props.parsed, props.context, props.flow, props.active) : [];
  const activeKey = props.active?.kind === "slot" ? props.active.key : null;

  return (
    <div className="flex flex-col gap-2xs">
      <div className="flex flex-wrap items-start justify-between gap-x-md gap-y-2xs">
        <ul className="flex min-w-0 flex-wrap items-center gap-2xs" aria-label="Slots">
          <li className="type-body-xs-strong text-strong">{action.phrase.verb}</li>
          {chipsOf(props.parsed, "").map((chip) => (
            <ChipItem
              key={chip.key}
              chip={chip}
              active={chip.key === activeKey}
              problem={chip.key in result.problems}
            />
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
    </div>
  );
}
