// The command bar: the whole workflow in one text input that is always on the page. The list under
// it offers values for the slot at the caret, the ghost text names what comes next, and Enter or
// the Sign button signs a complete command. Every row and chip is a button, so a command can be
// written by clicking alone.

import { RiArrowRightLine } from "@remixicon/react";
import {
  type KeyboardEvent,
  type ReactNode,
  type RefObject,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";

import type { CommandContext } from "@/command/context";
import { browse } from "@/command/history";
import { acceptedPlacement, slotPlacement } from "@/command/jump";
import type { Parsed, Placement, Role } from "@/command/parse";
import { checked, isComplete } from "@/command/problems";
import { type Hint, hintAt, type Suggestion } from "@/command/suggest";
import { wordsOf } from "@/command/words";
import type { Flow } from "./Flow";
import { SlotChips } from "./SlotChips";
import { shownToken, TokenMark } from "./TokenMark";

interface Props {
  inputRef: RefObject<HTMLInputElement | null>;
  text: string;
  parsed: Parsed;
  context: CommandContext;
  flow: Flow;
  history: string[];
  /** A command written from outside the box, with where its caret goes. */
  placement: Placement | null;
  placeholder: string;
  onText: (text: string) => void;
  onPlace: (placement: Placement) => void;
  /** Esc in the bar: it closes what the page shows over the command, or clears the command. */
  onEscape: () => void;
  /** The card of the command that landed last, shown under the bar until the next one starts. */
  landed: ReactNode;
}

/// What the box holds besides its text: the caret, the highlighted row, and the history entry
/// shown, where `-1` is the command being typed.
interface BoxState {
  caret: number;
  highlight: number;
  open: boolean;
  browsing: number;
  draft: string;
  /// The slot whose chip the person clicked, until the text or the caret changes.
  chosen: string | null;
}

const CLOSED: BoxState = {
  caret: 0,
  highlight: -1,
  open: false,
  browsing: -1,
  draft: "",
  chosen: null,
};

/// Where the caret goes once React writes new text.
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

/// ⌘K or Ctrl+K moves the focus to the bar from anywhere on the page.
function useFocusShortcut(inputRef: RefObject<HTMLInputElement | null>) {
  useEffect(() => {
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key.toLowerCase() !== "k" || !(event.metaKey || event.ctrlKey)) return;

      event.preventDefault();
      inputRef.current?.focus();
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  }, [inputRef]);
}

/// The words after the caret without the filler words that an accepted row already ends with, such
/// as the `for` of "sol for " before "for usdc". The row's first word is its value and always stays.
function withoutRepeat(insert: string, after: string): string {
  const inserted = wordsOf(insert).slice(1);
  const following = wordsOf(after);
  const lower = (text: string) => text.toLowerCase();
  const overlap = [...inserted.keys()]
    .map((index) => inserted.length - index)
    .find((count) =>
      inserted
        .slice(-count)
        .every((word, at) => lower(word.value) === lower(following[at]?.value ?? ""))
    );
  const last = overlap === undefined ? undefined : following[overlap - 1];

  return last === undefined ? after : after.slice(last.end).trimStart();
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
    const chosen = props.placement?.slot ?? null;
    setBox((current) => ({
      ...current,
      caret: at,
      open: true,
      highlight: -1,
      browsing: -1,
      chosen,
    }));
  }

  const caret = Math.min(box.caret, props.text.length);
  const hint = hintAt(props.text, caret, props.context, box.chosen);
  const { phase, preview } = props.flow;
  const complete = props.parsed.action !== null && isComplete(checked(props.parsed, props.context));
  const atEnd = caret === props.text.length;
  // A whole command keeps the list closed so its preview shows, until a space asks for options.
  const resting = complete && atEnd && !/\s$/.test(props.text) && preview.kind !== "problem";
  const listShown = box.open && phase === "draft" && hint.header !== null && !resting;

  const write = (text: string, next: Partial<BoxState>) => {
    nextCaret.current = next.caret ?? text.length;
    setBox((current) => ({
      ...current,
      highlight: -1,
      chosen: null,
      ...next,
      caret: nextCaret.current ?? 0,
    }));
    props.onText(text);
  };

  /// An empty insert, such as leaving the options out, also drops the space before the caret.
  const replaced = (insert: string) => {
    const typed = props.text.slice(0, hint.start);
    const before = insert === "" ? typed.trimEnd() : typed;
    const after = withoutRepeat(insert, props.text.slice(hint.end).trimStart());
    return { text: before + insert + after, caret: before.length + insert.length };
  };

  const replace = (insert: string) => {
    const next = replaced(insert);
    write(next.text, { caret: next.caret, open: true, browsing: -1 });
  };

  /// A click writes the whole command again, so the order of the clicks does not show in the text.
  const pick = (insert: string) => {
    const filled = hint.active?.kind === "slot" ? hint.active.key : null;
    const placed = acceptedPlacement(replaced(insert).text, filled, insert !== "", props.context);
    if (placed === null) replace(insert);
    else props.onPlace(placed);
  };

  const type = (text: string, at: number) => {
    setBox((current) => ({
      ...current,
      caret: at,
      open: true,
      highlight: -1,
      browsing: -1,
      chosen: null,
    }));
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

  const ready = phase === "draft" && preview.kind === "ready";
  return {
    box,
    setBox,
    hint,
    atEnd,
    complete,
    listShown,
    replace,
    pick,
    type,
    walkHistory,
    moveHighlight,
    ready,
  };
}

type Box = ReturnType<typeof useCommandBox>;

function onArrow(event: KeyboardEvent<HTMLInputElement>, box: Box) {
  event.preventDefault();
  const up = event.key === "ArrowUp";
  if (box.box.browsing >= 0 || !box.listShown) box.walkHistory(up ? 1 : -1);
  else box.moveHighlight(up ? -1 : 1);
}

function onKey(event: KeyboardEvent<HTMLInputElement>, props: Props, box: Box) {
  if (props.flow.phase !== "draft") return;

  const highlighted = box.listShown ? box.hint.items[box.box.highlight] : undefined;
  switch (event.key) {
    case "ArrowUp":
    case "ArrowDown":
      return onArrow(event, box);
    case "Tab":
      if (event.shiftKey || props.text === "") return;

      event.preventDefault();
      if (highlighted !== undefined) box.replace(highlighted.insert);
      else if (box.hint.tab !== null) box.replace(box.hint.tab);
      else if (box.listShown) box.moveHighlight(1);
      return;
    case "Enter":
      event.preventDefault();
      if (highlighted !== undefined) box.replace(highlighted.insert);
      else if (box.ready) props.flow.sign();
      else if (!box.complete && box.hint.tab !== null) box.replace(box.hint.tab);
      return;
    case "Escape":
      event.preventDefault();
      props.onEscape();
      return;
    case "ArrowRight":
      if (!box.atEnd || box.hint.completion === "" || box.hint.tab === null) return;

      event.preventDefault();
      box.replace(box.hint.tab);
      return;
  }
}

const TYPE =
  "font-bk-display text-[clamp(18px,2.4vw,22px)] leading-[1.3] font-medium py-3 max-[600px]:text-[17px]";
const SHORTCUT = /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘K" : "Ctrl K";

export function CommandLine(props: Props) {
  const box = useCommandBox(props);
  const listId = useId();
  const overlay = useRef<HTMLDivElement>(null);
  const draft = props.flow.phase === "draft";
  const highlighted = box.listShown ? box.box.highlight : -1;
  const followScroll = (input: HTMLInputElement) => {
    if (overlay.current !== null) overlay.current.scrollLeft = input.scrollLeft;
  };
  const caretFrom = (input: HTMLInputElement) => input.selectionStart ?? input.value.length;
  // After a landing the card under the bar matters more than the list of actions.
  const listShown = box.listShown && !(props.text === "" && props.landed !== null);
  useFocusShortcut(props.inputRef);

  return (
    <div className="flex flex-col gap-2.5">
      <div className="flex min-h-[72px] items-center gap-3 rounded-[18px] border-[1.5px] border-bk-ink bg-bk-surface py-2 ps-[22px] pe-2 shadow-[0_1px_0_var(--bk-ink),0_12px_32px_rgba(17,17,19,0.08)] max-[600px]:min-h-[60px] max-[600px]:gap-2 max-[600px]:py-1.5 max-[600px]:ps-4 max-[600px]:pe-1.5">
        <RiArrowRightLine aria-hidden className="size-[22px] shrink-0 max-[600px]:hidden" />
        <div className="relative min-w-0 flex-1">
          <Overlay
            ref={overlay}
            text={props.text}
            parsed={props.parsed}
            hint={box.hint}
            ghost={box.atEnd && draft}
          />
          <input
            ref={props.inputRef}
            role="combobox"
            aria-label="Command"
            aria-autocomplete="list"
            aria-expanded={listShown}
            aria-controls={listId}
            aria-activedescendant={highlighted >= 0 ? `${listId}-${highlighted}` : undefined}
            autoComplete="off"
            spellCheck={false}
            readOnly={!draft}
            placeholder={props.placeholder}
            value={props.text}
            className={`relative w-full border-0 bg-transparent text-bk-ink outline-none placeholder:text-bk-muted ${TYPE}`}
            onChange={(event) =>
              box.type(event.currentTarget.value, caretFrom(event.currentTarget))
            }
            onSelect={(event) => {
              const caret = caretFrom(event.currentTarget);
              box.setBox((current) =>
                current.caret === caret ? current : { ...current, caret, chosen: null }
              );
              followScroll(event.currentTarget);
            }}
            onScroll={(event) => followScroll(event.currentTarget)}
            onFocus={() => box.setBox((current) => ({ ...current, open: true }))}
            onBlur={() => box.setBox((current) => ({ ...current, open: false, highlight: -1 }))}
            onKeyDown={(event) => onKey(event, props, box)}
          />
        </div>
        <kbd className="shrink-0 rounded-[6px] border border-bk-line bg-bk-page px-[7px] py-1 font-bk-mono text-[12px] text-bk-subtle max-[600px]:hidden">
          {SHORTCUT}
        </kbd>
        <SignButton flow={props.flow} ready={box.ready} />
      </div>

      {props.landed}

      <SlotChips
        parsed={props.parsed}
        context={props.context}
        flow={props.flow}
        active={box.hint.active}
        onJump={(key) => {
          const placement = slotPlacement(props.parsed, key, props.context);
          if (placement !== null) props.onPlace(placement);
        }}
      />

      {listShown && (
        <SuggestionList
          id={listId}
          hint={box.hint}
          context={props.context}
          highlight={highlighted}
          onPick={(item) => box.pick(item.insert)}
          onHover={(index) => box.setBox((current) => ({ ...current, highlight: index }))}
        />
      )}
    </div>
  );
}

const SIGN_LABEL = { draft: "Sign", signing: "Signing…", landing: "Landing…", done: "Sign" };

/// Signs the ready command, as Enter does. On a phone it is an arrow, so the text keeps the width.
function SignButton(props: { flow: Flow; ready: boolean }) {
  const label = SIGN_LABEL[props.flow.phase];

  return (
    <button
      type="button"
      aria-label={label}
      disabled={!props.ready}
      onMouseDown={(event) => event.preventDefault()}
      onClick={props.flow.sign}
      className="bk-focus flex min-h-[52px] shrink-0 cursor-pointer items-center justify-center rounded-[12px] bg-bk-brand px-[22px] text-[16px] font-bold text-[#fff] disabled:cursor-default disabled:bg-bk-ghost max-[600px]:min-h-12 max-[600px]:w-12 max-[600px]:p-0"
    >
      <span className="max-[600px]:hidden">{label}</span>
      <RiArrowRightLine aria-hidden className="size-5 min-[601px]:hidden" />
    </button>
  );
}

const ROLE_UNDERLINE: Record<Role["kind"], string> = {
  verb: "decoration-bk-ghost",
  word: "",
  slot: "decoration-bk-ghost",
  extra: "decoration-bk-danger decoration-wavy",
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
      className={`pointer-events-none absolute inset-0 overflow-hidden whitespace-pre ${TYPE}`}
    >
      {words.map((word, index) => {
        const role = props.parsed.roles[index]?.kind ?? "extra";
        const active = word.start >= props.hint.start && word.end <= props.hint.end;
        return (
          <span key={word.start}>
            <span>{gaps[index]}</span>
            <span
              className={`text-transparent underline decoration-2 underline-offset-6 ${active ? "decoration-bk-brand" : ROLE_UNDERLINE[role]}`}
            >
              {props.text.slice(word.start, word.end)}
            </span>
          </span>
        );
      })}
      <span className="text-transparent">{props.text.slice(words.at(-1)?.end ?? 0)}</span>
      {props.ghost && (
        <span className="text-bk-ghost">
          {props.hint.completion}
          {props.hint.rest}
        </span>
      )}
    </div>
  );
}

/// The values for the caret's slot, under a title that names the slot. It sits in the page, so the
/// content under it moves down instead of being covered.
function SuggestionList(props: {
  id: string;
  hint: Hint;
  context: CommandContext;
  highlight: number;
  onPick: (item: Suggestion) => void;
  onHover: (index: number) => void;
}) {
  const { header, items } = props.hint;
  const headerId = `${props.id}-header`;
  const tabAt = props.highlight === -1 ? 0 : props.highlight;

  return (
    <div className="flex max-h-80 flex-col overflow-y-auto rounded-[16px] border border-bk-line bg-bk-surface p-2 shadow-[0_16px_48px_rgba(17,17,19,0.14)]">
      {header !== null && (
        <div id={headerId} className="px-2.5 pt-1.5 pb-2 text-[13px]">
          <span className="font-bold">{header.label}</span>
          {header.hint !== "" && <span className="text-bk-subtle"> — {header.hint}</span>}
        </div>
      )}
      <div id={props.id} role="listbox" aria-labelledby={headerId} className="flex flex-col">
        {items.map((item, index) => (
          <button
            key={item.id}
            id={`${props.id}-${index}`}
            type="button"
            role="option"
            tabIndex={-1}
            aria-selected={index === props.highlight}
            className={`flex min-h-11 w-full cursor-pointer items-center gap-2.5 rounded-[10px] px-2.5 text-start ${index === props.highlight ? "bg-bk-highlight" : ""}`}
            onMouseDown={(event) => event.preventDefault()}
            onMouseMove={() => props.onHover(index)}
            onClick={() => props.onPick(item)}
          >
            {item.mint !== undefined && (
              <TokenMark
                size="sm"
                token={shownToken(item.mint, props.context.wallet, props.context.wallet.holdings)}
              />
            )}
            <span className="min-w-0 flex-1 truncate font-medium">{item.label}</span>
            <span className="min-w-0 truncate text-[13px] text-bk-subtle">{item.detail}</span>
            <kbd
              className={`shrink-0 rounded-[5px] border border-bk-line px-1.5 py-0.5 font-bk-mono text-[11px] text-bk-subtle max-[600px]:hidden ${index === tabAt ? "" : "invisible"}`}
            >
              Tab
            </kbd>
          </button>
        ))}
      </div>
    </div>
  );
}
