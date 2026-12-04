// The command line: the whole workflow in one text input. The list under it offers values for the
// slot at the caret, the ghost text names what comes next, and Enter signs a complete command.

import { Input } from "@solana/ui/input";
import { Spinner } from "@solana/ui/spinner";
import { GROUP_LABEL, ITEM, LIST_SURFACE } from "@solana/ui/surfaces";
import {
  type KeyboardEvent,
  type RefObject,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { targetKey } from "@/command/derive";
import { isSet, optionsOf, type Scope, type SlotStep, stepsOf, valueAt } from "@/command/grammar";
import { browse } from "@/command/history";
import type { Parsed, Placement, Role } from "@/command/parse";
import { type Hint, hintAt, type Suggestion } from "@/command/suggest";
import { wordsOf } from "@/command/words";
import type { WalletState } from "./data";
import type { Flow } from "./Flow";
import { type Problems, problemsOf } from "./validate";

interface Props {
  inputRef: RefObject<HTMLInputElement | null>;
  text: string;
  parsed: Parsed;
  wallet: WalletState;
  scope: Scope;
  flow: Flow;
  history: string[];
  /** A command written from outside the box, with where its caret goes. */
  placement: Placement | null;
  placeholder: string;
  onText: (text: string) => void;
  onClear: () => void;
}

/// What the box holds besides its text: the caret, the highlighted row, and the history entry
/// shown, where `-1` is the command being typed.
interface BoxState {
  caret: number;
  highlight: number;
  open: boolean;
  browsing: number;
  draft: string;
}

const CLOSED: BoxState = { caret: 0, highlight: -1, open: false, browsing: -1, draft: "" };

/// Where the caret goes once React writes new text. A placement, an accepted suggestion or a
/// history entry sets it.
function useCaretTarget(inputRef: RefObject<HTMLInputElement | null>) {
  const target = useRef<number | null>(null);

  useLayoutEffect(() => {
    const at = target.current;
    const input = inputRef.current;
    if (at === null || input === null) return;

    target.current = null;
    input.setSelectionRange(at, at);
  });

  return target;
}

/// The state of the box and what each key does.
function useCommandBox(props: Props) {
  const [box, setBox] = useState(CLOSED);
  const nextCaret = useCaretTarget(props.inputRef);
  const [placed, setPlaced] = useState(props.placement);
  if (props.placement !== placed) {
    setPlaced(props.placement);
    const at = props.placement?.caret ?? props.text.length;
    nextCaret.current = at;
    setBox((current) => ({ ...current, caret: at, open: true, highlight: -1, browsing: -1 }));
  }

  const caret = Math.min(box.caret, props.text.length);
  const hint = hintAt(props.text, caret, props.wallet, props.scope);
  const { phase, preview } = props.flow;
  const complete =
    props.parsed.action !== null &&
    Object.keys(problemsOf(props.parsed.action, props.parsed.slots, props.wallet)).length === 0;
  const atEnd = caret === props.text.length;
  // A whole command keeps the list closed so its preview shows, until a space asks for options.
  const resting = complete && atEnd && !/\s$/.test(props.text);
  const listShown = box.open && phase === "draft" && hint.header !== null && !resting;

  const write = (text: string, next: Partial<BoxState>) => {
    nextCaret.current = next.caret ?? text.length;
    setBox((current) => ({ ...current, highlight: -1, ...next, caret: nextCaret.current ?? 0 }));
    props.onText(text);
  };

  /// Writes `insert` over the caret word, or over the typed verb, and puts the caret after it.
  const replace = (insert: string) => {
    const before = props.text.slice(0, hint.start);
    const after = props.text.slice(hint.end).trimStart();
    write(before + insert + after, {
      caret: before.length + insert.length,
      open: true,
      browsing: -1,
    });
  };

  const type = (text: string, caret: number) => {
    setBox((current) => ({ ...current, caret, open: true, highlight: -1, browsing: -1 }));
    props.onText(text);
  };

  const walkHistory = (step: 1 | -1) => {
    const index = browse(props.history, box.browsing, step);
    const draft = box.browsing === -1 ? props.text : box.draft;
    write(index === -1 ? draft : (props.history[index] ?? ""), {
      browsing: index,
      draft,
      open: false,
    });
  };

  const moveHighlight = (step: 1 | -1) => {
    const count = hint.items.length;
    setBox((current) => ({
      ...current,
      highlight: Math.max(-1, Math.min(count - 1, current.highlight + step)),
    }));
  };

  return {
    box,
    setBox,
    hint,
    caret,
    atEnd,
    complete,
    listShown,
    replace,
    type,
    walkHistory,
    moveHighlight,
    ready: phase === "draft" && preview.kind === "ready",
  };
}

type Box = ReturnType<typeof useCommandBox>;

function onKey(event: KeyboardEvent<HTMLInputElement>, props: Props, box: Box) {
  const { phase } = props.flow;
  if (phase === "done") {
    if (event.key === "Enter" || event.key === "Escape") {
      event.preventDefault();
      props.onClear();
    }
    return;
  }

  if (phase !== "draft") return;

  const highlighted = box.listShown ? box.hint.items[box.box.highlight] : undefined;
  const browsing = box.box.browsing >= 0;

  switch (event.key) {
    case "ArrowUp":
    case "ArrowDown": {
      event.preventDefault();
      const up = event.key === "ArrowUp";
      const history = browsing || !box.listShown;
      if (history) box.walkHistory(up ? 1 : -1);
      else box.moveHighlight(up ? -1 : 1);
      return;
    }
    case "Tab": {
      if (event.shiftKey || props.text === "") return;

      event.preventDefault();
      if (highlighted !== undefined) box.replace(highlighted.insert);
      else if (box.hint.tab !== null) box.replace(box.hint.tab);
      else if (box.listShown) box.moveHighlight(1);
      return;
    }
    case "Enter": {
      event.preventDefault();
      if (highlighted !== undefined) box.replace(highlighted.insert);
      else if (box.ready) props.flow.sign();
      else if (!box.complete && box.hint.tab !== null) box.replace(box.hint.tab);
      return;
    }
    case "Escape": {
      event.preventDefault();
      if (box.listShown) box.setBox((current) => ({ ...current, open: false, highlight: -1 }));
      else props.onClear();
      return;
    }
    case "ArrowRight": {
      const { tab, completion } = box.hint;
      if (!box.atEnd || completion === "" || tab === null) return;

      event.preventDefault();
      box.replace(tab);
      return;
    }
  }
}

export function CommandLine(props: Props) {
  const box = useCommandBox(props);
  const listId = useId();
  const overlay = useRef<HTMLDivElement>(null);
  const { phase } = props.flow;
  const highlighted = box.listShown ? box.box.highlight : -1;
  const followScroll = (input: HTMLInputElement) => {
    if (overlay.current !== null) overlay.current.scrollLeft = input.scrollLeft;
  };
  const caretFrom = (input: HTMLInputElement) => input.selectionStart ?? input.value.length;

  return (
    <div className="relative flex flex-col gap-xs">
      <div className="relative">
        <Input
          ref={props.inputRef}
          size="lg"
          role="combobox"
          aria-label="Command"
          aria-autocomplete="list"
          aria-expanded={box.listShown}
          aria-controls={listId}
          aria-activedescendant={highlighted >= 0 ? `${listId}-${highlighted}` : undefined}
          autoComplete="off"
          spellCheck={false}
          readOnly={phase !== "draft"}
          placeholder={props.placeholder}
          value={props.text}
          onChange={(event) => box.type(event.currentTarget.value, caretFrom(event.currentTarget))}
          onSelect={(event) => {
            const caret = caretFrom(event.currentTarget);
            box.setBox((current) => (current.caret === caret ? current : { ...current, caret }));
            followScroll(event.currentTarget);
          }}
          onScroll={(event) => followScroll(event.currentTarget)}
          onFocus={() => box.setBox((current) => ({ ...current, open: true }))}
          onBlur={() => box.setBox((current) => ({ ...current, open: false, highlight: -1 }))}
          onKeyDown={(event) => onKey(event, props, box)}
        />
        <Overlay
          ref={overlay}
          text={props.text}
          parsed={props.parsed}
          hint={box.hint}
          ghost={box.atEnd && phase === "draft"}
        />
      </div>

      <div className="flex flex-wrap items-start justify-between gap-x-md gap-y-2xs">
        <SlotChips
          parsed={props.parsed}
          active={box.hint.active}
          wallet={props.wallet}
          draft={phase === "draft"}
        />
        <CommandStatus flow={props.flow} wallet={props.wallet} complete={box.complete} />
      </div>
      <CommandProblems {...props} hint={box.hint} />

      {box.listShown && (
        <SuggestionList
          id={listId}
          hint={box.hint}
          highlight={highlighted}
          onPick={(item) => box.replace(item.insert)}
          onHover={(index) => box.setBox((current) => ({ ...current, highlight: index }))}
        />
      )}
    </div>
  );
}

const ROLE_UNDERLINE: Record<Role["kind"], string> = {
  verb: "decoration-(--content-muted)",
  word: "",
  slot: "decoration-(--content-muted)",
  extra: "decoration-(--content-feedback-danger) decoration-wavy",
};

/// The typed text drawn again, invisibly, so each word can carry an underline by its role and the
/// ghost starts where the text ends. The caret word's underline is the brand color.
function Overlay(props: {
  ref: RefObject<HTMLDivElement | null>;
  text: string;
  parsed: Parsed;
  hint: Hint;
  ghost: boolean;
}) {
  const words = wordsOf(props.text);
  const gaps = words.map((word, index) => props.text.slice(words[index - 1]?.end ?? 0, word.start));

  return (
    <div
      ref={props.ref}
      aria-hidden
      className="pointer-events-none absolute inset-0 flex items-center overflow-hidden whitespace-pre border-(length:--border-width-control) border-transparent px-control-lg type-control-lg"
    >
      {words.map((word, index) => {
        const role = props.parsed.roles[index]?.kind ?? "extra";
        const active = word.start >= props.hint.start && word.end <= props.hint.end;
        return (
          <span key={word.start}>
            <span>{gaps[index]}</span>
            <span
              className={`text-transparent underline decoration-2 underline-offset-6 ${active ? "decoration-(--content-brand)" : ROLE_UNDERLINE[role]}`}
            >
              {props.text.slice(word.start, word.end)}
            </span>
          </span>
        );
      })}
      <span className="text-transparent">{props.text.slice(words.at(-1)?.end ?? 0)}</span>
      {props.ghost && (
        <>
          <span className="text-muted">{props.hint.completion}</span>
          <span className="text-muted italic opacity-70">{props.hint.rest}</span>
        </>
      )}
    </div>
  );
}

/// The command's slots in order, each with what the command fills it with. The caret's slot is
/// marked, so it is clear which value the list offers. Problems show only while it can change.
function SlotChips(props: {
  parsed: Parsed;
  active: Role | null;
  wallet: WalletState;
  draft: boolean;
}) {
  const { action, slots } = props.parsed;
  if (action === null) {
    return <span className="type-body-xs text-subtle">Start with an action</span>;
  }

  const problems = props.draft ? problemsOf(action, slots, props.wallet) : {};
  const shortened = (value: string) =>
    value.length > 20 && !/\s/.test(value) ? `${value.slice(0, 4)}…${value.slice(-4)}` : value;
  const chipOf = (step: SlotStep, label: string, value: string) => {
    const key = targetKey(step.target);
    return {
      key,
      label,
      value: shortened(value),
      active: props.active?.kind === "slot" && props.active.key === key,
      problem: problemOf(step, problems) !== undefined,
    };
  };
  const template = stepsOf(action, props.wallet).flatMap((step) =>
    step.kind === "slot"
      ? [chipOf(step, step.label.toLowerCase(), valueAt(slots, step.target))]
      : []
  );
  const modifiers = optionsOf(action, props.wallet)
    .filter((option) => isSet(slots, option.slot.target))
    .map((option) =>
      chipOf(option.slot, option.words.join(" "), valueAt(slots, option.slot.target) || "none")
    );
  const chips = [...template, ...modifiers];

  return (
    <ul className="flex min-w-0 flex-wrap items-center gap-2xs" aria-label="Slots">
      <li className="type-body-xs-strong text-strong">{action.title}</li>
      {chips.map((chip) => (
        <li
          key={chip.key}
          aria-current={chip.active ? "step" : undefined}
          className={`inline-flex max-w-full items-baseline gap-1 rounded-full border px-2 py-px type-body-xs ${
            chip.active
              ? "border-brand bg-brand-subtle"
              : chip.value === ""
                ? "border-dashed border-default"
                : chip.problem
                  ? "border-danger"
                  : "border-default"
          }`}
        >
          <span className="text-subtle">{chip.label}</span>
          {chip.value !== "" && <span className="truncate text-strong">{chip.value}</span>}
        </li>
      ))}
    </ul>
  );
}

/// A slot's problem. A generic action's problems name their field themselves.
function problemOf(step: SlotStep, problems: Problems): string | undefined {
  return "page" in step.target ? problems[step.target.page] : problems.values;
}

/// What Enter does now, or what the signing is waiting for.
function CommandStatus(props: { flow: Flow; wallet: WalletState; complete: boolean }) {
  const { phase, preview } = props.flow;
  const line = (spin: boolean, text: string, tone = "text-subtle") => (
    <span role="status" className={`flex items-center gap-xs type-body-xs ${tone}`}>
      {spin && <Spinner aria-hidden />}
      {text}
    </span>
  );

  switch (phase) {
    case "signing":
      return line(true, `Waiting for ${props.wallet.ownerWallet}…`);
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

/// The problems with the slots the command has passed, each named by its slot. The slot at the
/// caret shows its problem only once no suggestion completes it.
function CommandProblems(props: Props & { hint: Hint }) {
  const { action, slots, next } = props.parsed;
  if (action === null || props.flow.phase !== "draft") return null;

  const problems = problemsOf(action, slots, props.wallet);
  const { active, items } = props.hint;
  const typing = items.length > 0 && active?.kind === "slot" ? active.key : null;
  const lines = stepsOf(action, props.wallet)
    .slice(0, next)
    .flatMap((step) => {
      const problem = step.kind === "slot" ? problemOf(step, problems) : undefined;
      if (step.kind !== "slot" || problem === undefined || targetKey(step.target) === typing) {
        return [];
      }

      const named = "page" in step.target ? `${step.label}: ` : "";
      return [`${named}${problem.charAt(0).toLowerCase()}${problem.slice(1)}`];
    });
  if (lines.length === 0) return null;

  return (
    <ul className="flex flex-col type-body-xs text-danger" aria-live="polite">
      {[...new Set(lines)].map((line) => (
        <li key={line}>{line}</li>
      ))}
    </ul>
  );
}

/// The suggestions for the caret's slot, under a header that names the slot.
function SuggestionList(props: {
  id: string;
  hint: Hint;
  highlight: number;
  onPick: (item: Suggestion) => void;
  onHover: (index: number) => void;
}) {
  const { header, items } = props.hint;
  const headerId = `${props.id}-header`;

  return (
    <div
      className={`${LIST_SURFACE} absolute inset-x-0 top-full z-(--z-floating) mt-1 flex max-h-80 flex-col overflow-y-auto p-(--list-pad)`}
    >
      {header !== null && (
        <div id={headerId} className={GROUP_LABEL}>
          <span className="text-strong">{header.label}</span>
          {header.hint !== "" && <span> — {header.hint}</span>}
        </div>
      )}
      <div id={props.id} role="listbox" aria-labelledby={headerId}>
        {items.map((item, index) => (
          <div
            key={item.id}
            id={`${props.id}-${index}`}
            role="option"
            tabIndex={-1}
            aria-selected={index === props.highlight}
            data-highlighted={index === props.highlight ? "" : undefined}
            className={`${ITEM} justify-between`}
            onMouseDown={(event) => event.preventDefault()}
            onMouseMove={() => props.onHover(index)}
            onClick={() => props.onPick(item)}
            onKeyDown={() => undefined}
          >
            <span className="min-w-0 truncate">{item.label}</span>
            <span className="flex shrink-0 items-center gap-xs type-body-xs text-subtle">
              {item.detail}
              {index === 0 && props.highlight === -1 && (
                <kbd className="rounded-xs border border-default px-1 type-body-xs">Tab</kbd>
              )}
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}
