// The command bar: the whole workflow in one text input that is always on the page. The list under
// it offers values for the slot at the caret, the ghost text names what comes next, and Enter or
// the Sign button signs a complete command. Every row and chip is a button, so a command can be
// written by clicking alone.

import { RiArrowRightLine } from "@remixicon/react";
import { Button } from "@solana/ui/button";
import { GROUP_LABEL, ITEM, LIST_VARS } from "@solana/ui/surfaces";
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
import {
  enterResult,
  FIRST,
  type Highlight,
  highlightedIndex,
  highlightedRow,
  steppedHighlight,
} from "@/command/highlight";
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
  highlight: Highlight;
  open: boolean;
  browsing: number;
  draft: string;
  /// The slot whose chip the person clicked, until the text or the caret changes.
  chosen: string | null;
}

const CLOSED: BoxState = {
  caret: 0,
  highlight: FIRST,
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
      highlight: FIRST,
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
  // After a landing the card under the bar matters more than the list of actions.
  const landedShown = props.text === "" && props.landed !== null;
  const listShown =
    box.open && phase === "draft" && hint.header !== null && !resting && !landedShown;

  const write = (text: string, next: Partial<BoxState>) => {
    nextCaret.current = next.caret ?? text.length;
    setBox((current) => ({
      ...current,
      highlight: FIRST,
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
      highlight: FIRST,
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

  const moveHighlight = (step: 1 | -1) =>
    setBox((current) => ({
      ...current,
      highlight: steppedHighlight(current.highlight, hint.items.length, step),
    }));

  const ready = phase === "draft" && preview.kind === "ready";
  return {
    box,
    setBox,
    hint,
    caret,
    atEnd,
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

/// A moved highlight wins over what Tab writes with no row chosen, and the preselected row comes last.
function tabKey(box: Box, row: Suggestion | undefined, moved: boolean) {
  const insert = (moved ? row?.insert : undefined) ?? box.hint.tab ?? row?.insert;
  if (insert !== undefined) box.replace(insert);
}

const enterOf = (props: Props, box: Box) =>
  enterResult({
    text: props.text,
    caret: box.caret,
    hint: box.hint,
    highlight: box.box.highlight,
    listShown: box.listShown,
    preview: props.flow.preview.kind,
  });

function enterKey(props: Props, box: Box) {
  const result = enterOf(props, box);
  if (result.kind === "insert") box.replace(result.insert);
  else if (result.kind === "sign") props.flow.sign();
}

function onKey(event: KeyboardEvent<HTMLInputElement>, props: Props, box: Box) {
  if (props.flow.phase !== "draft") return;

  const { highlight } = box.box;
  const highlighted = highlightedRow({ hint: box.hint, highlight, listShown: box.listShown });
  switch (event.key) {
    case "ArrowUp":
    case "ArrowDown":
      return onArrow(event, box);
    case "Tab":
      if (event.shiftKey || props.text === "") return;

      event.preventDefault();
      return tabKey(box, highlighted, highlight.kind === "moved");
    case "Enter":
      event.preventDefault();
      return enterKey(props, box);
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

const TYPE = "type-body-lg py-xs max-sm:type-body-md";
const SHORTCUT = /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘K" : "Ctrl K";

export function CommandLine(props: Props) {
  const box = useCommandBox(props);
  const listId = useId();
  const overlay = useRef<HTMLDivElement>(null);
  const draft = props.flow.phase === "draft";
  const highlighted = box.listShown
    ? highlightedIndex(box.box.highlight, box.hint.items.length)
    : -1;
  const followScroll = (input: HTMLInputElement) => {
    if (overlay.current !== null) overlay.current.scrollLeft = input.scrollLeft;
  };
  const caretFrom = (input: HTMLInputElement) => input.selectionStart ?? input.value.length;
  const { listShown } = box;
  useFocusShortcut(props.inputRef);

  return (
    <div className="flex flex-col gap-sm">
      <div className="flex min-h-14 items-center gap-sm rounded-lg border border-default bg-elevated py-2xs ps-lg pe-2xs shadow-elevation-1 focus-within:border-brand max-sm:min-h-12 max-sm:ps-md">
        <RiArrowRightLine aria-hidden className="size-icon-sm shrink-0 text-subtle max-sm:hidden" />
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
            className={`relative w-full border-0 bg-transparent text-strong outline-none placeholder:text-muted ${TYPE}`}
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
            onBlur={() => box.setBox((current) => ({ ...current, open: false, highlight: FIRST }))}
            onKeyDown={(event) => onKey(event, props, box)}
          />
        </div>
        <kbd className="shrink-0 rounded-xs border border-default bg-emphasized px-1.5 py-0.5 type-mono-xs text-subtle max-sm:hidden">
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
          acceptKey={enterOf(props, box).kind === "insert" ? "Enter" : "Tab"}
          onPick={(item) => box.pick(item.insert)}
          onHover={(index) =>
            box.setBox((current) => ({ ...current, highlight: { kind: "moved", index } }))
          }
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
    <Button
      size="lg"
      aria-label={label}
      disabled={!props.ready}
      onMouseDown={(event) => event.preventDefault()}
      onClick={props.flow.sign}
      className="shrink-0 max-sm:w-control-lg max-sm:px-0"
    >
      <span className="max-sm:hidden">{label}</span>
      <RiArrowRightLine aria-hidden className="sm:hidden" />
    </Button>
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
      className={`pointer-events-none absolute inset-0 overflow-hidden whitespace-pre ${TYPE}`}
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
        <span className="text-muted">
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
  /** The key that accepts the highlighted row, which the row names. */
  acceptKey: "Enter" | "Tab";
  onPick: (item: Suggestion) => void;
  onHover: (index: number) => void;
}) {
  const { header, items } = props.hint;
  const headerId = `${props.id}-header`;

  return (
    <div
      className={`${LIST_VARS} flex max-h-80 flex-col overflow-y-auto rounded-(--list-r) bg-floating p-(--list-pad) text-strong shadow-elevation-3 [--list-row-h:var(--size-control-lg)]`}
    >
      {header !== null && (
        <div id={headerId} className={GROUP_LABEL}>
          <span className="text-strong">{header.label}</span>
          {header.hint !== "" && <span> — {header.hint}</span>}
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
            data-highlighted={index === props.highlight ? "" : undefined}
            className={`${ITEM} w-full cursor-pointer text-start`}
            onMouseDown={(event) => event.preventDefault()}
            onMouseMove={() => props.onHover(index)}
            onClick={() => props.onPick(item)}
          >
            {item.mint !== undefined && (
              <TokenMark
                size="xs"
                token={shownToken(item.mint, props.context.wallet, props.context.wallet.holdings)}
              />
            )}
            <span className="min-w-0 flex-1 truncate">{item.label}</span>
            <span className="min-w-0 truncate type-body-xs text-subtle">{item.detail}</span>
            <kbd
              className={`shrink-0 rounded-xs border border-default px-1 type-body-xs text-subtle max-sm:hidden ${index === props.highlight ? "" : "invisible"}`}
            >
              {props.acceptKey}
            </kbd>
          </button>
        ))}
      </div>
    </div>
  );
}
