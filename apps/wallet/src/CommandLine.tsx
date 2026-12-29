// The command bar: the whole workflow in one text input that is always on the page. The list under
// it offers values for the slot at the caret, the ghost text names what comes next, and Enter or
// the Sign button signs a complete command. Every row and chip is a button, so a command can be
// written by clicking alone.

import { acceptedRow, replacedText } from "@intents/command/accept";
import type { CommandContext } from "@intents/command/context";
import { foldedFiller } from "@intents/command/fold";
import {
  enterResult,
  FIRST,
  type Highlight,
  highlightedIndex,
  steppedHighlight,
  tabInsert,
} from "@intents/command/highlight";
import { browse } from "@intents/command/history";
import { slotPlacement } from "@intents/command/jump";
import type { Parsed, Placement, Role } from "@intents/command/parse";
import { checked, isComplete } from "@intents/command/problems";
import { type Hint, hintAt, type Suggestion } from "@intents/command/suggest";
import { type Word, wordsOf } from "@intents/command/words";
import { RiArrowRightLine, RiCloseLine } from "@remixicon/react";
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

import type { WalletState } from "@/data";
import type { Flow } from "./Flow";
import { useKeyboardHints } from "./media";
import { PendingRows } from "./PendingRows";
import type { PlacedRoute } from "./RouteList";
import { SignButton } from "./SignButton";
import { SlotChips } from "./SlotChips";
import { shownToken, TokenMark } from "./TokenMark";
import { TOUCH_BUTTON } from "./touch";

interface Props {
  inputRef: RefObject<HTMLTextAreaElement | null>;
  text: string;
  parsed: Parsed;
  context: CommandContext<WalletState>;
  flow: Flow;
  history: string[];
  /** A command written from outside the box, with where its caret goes. */
  placement: Placement | null;
  placeholder: string;
  /// The name of the box, when a page asks its own question, such as the scope page.
  label?: string;
  /// Where the first step ends, before a typed `then`. `parsed` reads the text up to it.
  commandEnd: number;
  /// The box's step in the plan, or `null` for a plan of one command.
  stepNumber: number | null;
  onText: (text: string) => void;
  onPlace: (placement: Placement) => void;
  /** Esc in the bar: it closes what the page shows over the command, or clears the command. */
  onEscape: () => void;
  /** The card of the command that landed last, shown under the bar until the next one starts. */
  landed: ReactNode;
  /** The routes that route selection quoted, which the list offers while the command keeps them. */
  route: PlacedRoute | null;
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
  /// On a touch screen, whether the person asked for the list of a whole command: they tapped the
  /// box or typed a space. The space that a picked row ends with does not ask.
  asked: boolean;
}

const CLOSED: BoxState = {
  caret: 0,
  highlight: FIRST,
  open: false,
  browsing: -1,
  draft: "",
  chosen: null,
  asked: false,
};

/// The box shows this many lines of a long command, and then scrolls.
const MAX_LINES = 4;

/// The height of `text` in the box as the box wraps it, with no room under it.
function wrappedHeight(box: HTMLTextAreaElement, text: string): number {
  const { value, style } = box;
  const { height, paddingBottom } = style;
  style.height = "0px";
  style.paddingBottom = "0px";
  box.value = text;
  const measured = box.scrollHeight;
  box.value = value;
  style.height = height;
  style.paddingBottom = paddingBottom;
  return measured;
}

/// Scrolls the box so that the caret's line shows, and the ghost text too for a caret at the end.
/// The box does this for a caret that the person moves, but not for one that a script sets.
function revealCaret(box: HTMLTextAreaElement, overlay: HTMLDivElement | null, at: number) {
  const line = Number.parseFloat(getComputedStyle(box).lineHeight);
  const caretBottom = wrappedHeight(box, box.value.slice(0, at));

  box.setSelectionRange(at, at);
  if (at === box.value.length) {
    box.scrollTop = box.scrollHeight;
    return;
  }

  const lowest = caretBottom + underlineRoom(overlay) - box.clientHeight;
  box.scrollTop = Math.min(Math.max(box.scrollTop, lowest), caretBottom - line);
}

/// Where the caret goes once React writes new text.
function useCaretTarget(inputRef: RefObject<HTMLTextAreaElement | null>) {
  const target = useRef<number | null>(null);

  useLayoutEffect(() => {
    const at = target.current;
    const input = inputRef.current;
    if (at === null || input === null) return;

    target.current = null;
    revealCaret(input, overlayOf(input), at);
  });

  return target;
}

/// The overlay sits just before the box.
const overlayOf = (box: HTMLTextAreaElement) =>
  box.previousElementSibling instanceof HTMLDivElement ? box.previousElementSibling : null;

/// The room under the last line that its underline takes: the overlay's bottom padding.
const underlineRoom = (overlay: HTMLDivElement | null) =>
  overlay === null ? 0 : Number.parseFloat(getComputedStyle(overlay).paddingBottom);

/// The box grows to fit the command and its ghost text, up to `MAX_LINES` lines. Room under the
/// text for the last underline and the ghost's extra lines lets the box scroll to the ghost's end,
/// with each ghost line under the same typed line.
function useFittedBox(
  inputRef: RefObject<HTMLTextAreaElement | null>,
  overlay: RefObject<HTMLDivElement | null>
) {
  useLayoutEffect(() => {
    const box = inputRef.current;
    const shown = overlay.current;
    if (box === null || shown === null) return;

    const room = underlineRoom(shown);
    const most = Number.parseFloat(getComputedStyle(box).lineHeight) * MAX_LINES;
    const text = wrappedHeight(box, box.value);
    box.style.height = "0px";
    const ghost = shown.scrollHeight - room;
    box.style.paddingBottom = `${room + Math.max(0, ghost - text)}px`;
    box.style.height = `${Math.min(Math.max(text, ghost), most) + room}px`;
    shown.scrollTop = box.scrollTop;
  });
}

/// Whether the ghost text moves a typed word. A ghost after a hyphen can move the line break before
/// it, and the box has no ghost, so the overlay would then break the words at other places.
export function ghostMovesWords(overlay: HTMLElement, ghost: HTMLElement): boolean {
  const layout = () =>
    [...overlay.querySelectorAll("[data-word]")]
      .flatMap((word) => [...word.getClientRects()])
      .map((rect) => `${rect.top} ${rect.left} ${rect.width}`)
      .join();

  ghost.hidden = true;
  const without = layout();
  ghost.hidden = false;
  return layout() !== without;
}

/// Hides the ghost text when it would move a typed word, so each underline stays under its word.
function useSteadyGhost(overlay: RefObject<HTMLDivElement | null>) {
  useLayoutEffect(() => {
    const shown = overlay.current;
    const ghost = shown?.querySelector<HTMLElement>("[data-ghost]");
    if (shown == null || ghost == null) return;

    ghost.hidden = ghostMovesWords(shown, ghost);
  });
}

/// The command as one line. Enter never writes a newline, and a pasted one becomes a space.
const oneLine = (text: string) => text.replace(/\r\n|\r|\n/g, " ");

/// ⌘K or Ctrl+K moves the focus to the bar from anywhere on the page.
function useFocusShortcut(inputRef: RefObject<HTMLTextAreaElement | null>) {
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

/// Runs a callback after the click that is in progress. The list is in the page's flow, so one that
/// closes on the press moves the pressed button away from the pointer, and the click is lost.
function useAfterClick() {
  const pressed = useRef(false);

  useEffect(() => {
    const press = () => {
      pressed.current = true;
    };
    const release = () => {
      pressed.current = false;
    };

    addEventListener("pointerdown", press, true);
    for (const end of POINTER_ENDS) addEventListener(end, release, true);
    return () => {
      removeEventListener("pointerdown", press, true);
      for (const end of POINTER_ENDS) removeEventListener(end, release, true);
    };
  }, []);

  return (run: () => void) => {
    if (!pressed.current) {
      setTimeout(run);
      return;
    }

    const settled = new AbortController();
    const onEnd = () => {
      settled.abort();
      setTimeout(run);
    };
    for (const end of POINTER_ENDS)
      addEventListener(end, onEnd, { capture: true, signal: settled.signal });
  };
}

/// The browser sends the click in the same task as `pointerup`.
const POINTER_ENDS = ["pointerup", "pointercancel"] as const;

function useBoxState(props: Pick<Props, "inputRef" | "placement" | "text">) {
  const [box, setBox] = useState(CLOSED);
  const nextCaret = useCaretTarget(props.inputRef);
  const [placed, setPlaced] = useState<Placement | null>(null);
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
      asked: chosen !== null,
    }));
  }

  return { box, setBox, nextCaret };
}

function showsSuggestions(props: Props, box: BoxState, hint: Hint, touch: boolean) {
  const complete = props.parsed.action !== null && isComplete(checked(props.parsed, props.context));
  const atEnd = box.caret >= props.text.length;
  // A whole command keeps the list closed so its preview shows, until the person asks for options.
  const asked = touch ? box.asked : /\s$/.test(props.text);
  const resting = complete && atEnd && !asked && props.flow.preview.kind !== "problem";
  // After a landing the card under the bar matters more than the list of actions.
  const landedShown = props.text === "" && props.landed !== null;
  return (
    box.open && props.flow.phase === "draft" && hint.header !== null && !resting && !landedShown
  );
}

/// The state of the box and what each key does.
function useCommandBox(props: Props) {
  const { box, setBox, nextCaret } = useBoxState(props);
  const caret = Math.min(box.caret, props.text.length);
  const hint = hintAt(props.text, caret, props.context, box.chosen);
  const { phase, preview } = props.flow;
  const atEnd = caret === props.text.length;
  const listShown = showsSuggestions(props, box, hint, !useKeyboardHints());

  const write = (text: string, next: Partial<BoxState>) => {
    nextCaret.current = next.caret ?? text.length;
    setBox((current) => ({
      ...current,
      highlight: FIRST,
      chosen: null,
      asked: false,
      ...next,
      caret: nextCaret.current ?? 0,
    }));
    props.onText(text);
  };

  const writeReplaced = (placement: Placement) =>
    write(placement.text, { caret: placement.caret, open: true, browsing: -1 });

  const replace = (insert: string) => writeReplaced(replacedText(props.text, hint, insert));

  const pick = (insert: string) => {
    const accepted = acceptedRow(props.text, hint, insert, props.context);
    if (accepted.kind === "replaced") writeReplaced(accepted.placement);
    else props.onPlace(accepted.placement);
  };

  const type = (typed: string, typedAt: number) => {
    const { text, caret: at } = foldedFiller(typed, typedAt, props.context);
    if (text !== typed) nextCaret.current = at;
    setBox((current) => ({
      ...current,
      caret: at,
      open: true,
      highlight: FIRST,
      browsing: -1,
      chosen: null,
      asked: /\s$/.test(text),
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

function onArrow(event: KeyboardEvent<HTMLTextAreaElement>, box: Box) {
  event.preventDefault();
  const up = event.key === "ArrowUp";
  if (box.box.browsing >= 0 || !box.listShown) box.walkHistory(up ? 1 : -1);
  else box.moveHighlight(up ? -1 : 1);
}

function tabKey(box: Box) {
  const insert = tabInsert({
    hint: box.hint,
    highlight: box.box.highlight,
    listShown: box.listShown,
  });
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

/// Enter on a shown preview refreshes an expired one and waits while one refreshes. A row accepts
/// Enter there only when an arrow key or the mouse moved the highlight. True when Enter is spent.
function enterOnLapsedPreview(props: Props, box: Box): boolean {
  if (props.flow.preview.kind !== "ready" || box.box.highlight.kind === "moved") return false;

  switch (props.flow.validity?.kind) {
    case "expired":
      props.flow.refresh();
      return true;
    case "refreshing":
      return true;
    default:
      return false;
  }
}

function enterKey(props: Props, box: Box) {
  if (enterOnLapsedPreview(props, box)) return;

  const result = enterOf(props, box);
  if (result.kind === "insert") box.replace(result.insert);
  else if (result.kind === "sign") props.flow.sign();
}

function onKey(event: KeyboardEvent<HTMLTextAreaElement>, props: Props, box: Box) {
  if (props.flow.phase !== "draft") return;

  switch (event.key) {
    case "ArrowUp":
    case "ArrowDown":
      return onArrow(event, box);
    case "Tab":
      if (event.shiftKey || props.text === "") return;

      event.preventDefault();
      return tabKey(box);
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

const TYPE = "type-body-lg max-sm:type-body-md";
/// The box and the overlay wrap a long command at the same places.
const WRAP = "whitespace-pre-wrap [overflow-wrap:break-word]";
const SHORTCUT = /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘K" : "Ctrl K";

function CommandInput({
  command,
  box,
  listId,
  highlighted,
}: {
  command: Props;
  box: Box;
  listId: string;
  highlighted: number;
}) {
  const overlay = useRef<HTMLDivElement>(null);
  const draft = command.flow.phase === "draft";
  const followScroll = (input: HTMLTextAreaElement) => {
    if (overlay.current !== null) overlay.current.scrollTop = input.scrollTop;
  };
  const caretFrom = (input: HTMLTextAreaElement) => input.selectionStart ?? input.value.length;
  const { listShown } = box;
  useSteadyGhost(overlay);
  useFittedBox(command.inputRef, overlay);

  const afterClick = useAfterClick();
  const closeList = () => {
    if (document.activeElement === command.inputRef.current) return;

    box.setBox((current) => ({ ...current, open: false, highlight: FIRST }));
  };

  return (
    <div className="flex min-h-14 items-center gap-sm rounded-lg border border-default bg-elevated py-2xs ps-lg pe-2xs shadow-elevation-1 focus-within:border-brand max-sm:min-h-12 max-sm:ps-md">
      <RiArrowRightLine aria-hidden className="size-icon-sm shrink-0 text-subtle max-sm:hidden" />
      <div className="min-w-0 flex-1 pt-xs">
        <div className="relative">
          <Overlay
            ref={overlay}
            text={command.text}
            parsed={command.parsed}
            commandEnd={command.commandEnd}
            hint={box.hint}
            ghost={box.atEnd && draft}
          />
          <textarea
            ref={command.inputRef}
            role="combobox"
            aria-label={command.label ?? "Command"}
            aria-autocomplete="list"
            aria-expanded={listShown}
            aria-controls={listId}
            aria-activedescendant={highlighted >= 0 ? `${listId}-${highlighted}` : undefined}
            rows={1}
            autoComplete="off"
            spellCheck={false}
            readOnly={!draft}
            placeholder={command.placeholder}
            value={command.text}
            className={`relative block w-full resize-none overflow-y-auto border-0 bg-transparent text-strong outline-none [scrollbar-width:none] placeholder:text-muted ${WRAP} ${TYPE}`}
            onChange={(event) => {
              const input = event.currentTarget;
              const caret = oneLine(input.value.slice(0, caretFrom(input))).length;
              box.type(oneLine(input.value), caret);
            }}
            onSelect={(event) => {
              const caret = caretFrom(event.currentTarget);
              box.setBox((current) =>
                current.caret === caret ? current : { ...current, caret, chosen: null }
              );
            }}
            onScroll={(event) => followScroll(event.currentTarget)}
            onFocus={() => box.setBox((current) => ({ ...current, open: true }))}
            onClick={() => box.setBox((current) => ({ ...current, open: true, asked: true }))}
            onBlur={() => afterClick(closeList)}
            onKeyDown={(event) => onKey(event, command, box)}
          />
        </div>
      </div>
      <InputEnd command={command} box={box} />
    </div>
  );
}

/// The controls at the end of the box. A touch screen has no Esc key, so the box shows a clear
/// button while it holds a command.
function InputEnd({ command, box }: { command: Props; box: Box }) {
  const hints = useKeyboardHints();
  const clearable = command.text !== "" && command.flow.phase === "draft";

  return (
    <>
      {clearable && (
        <Button
          variant="ghost"
          size="sm"
          aria-label="Clear the command"
          icon={<RiCloseLine />}
          className={`shrink-0 text-subtle ${TOUCH_BUTTON}`}
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => box.type("", 0)}
        />
      )}
      {hints && (
        <kbd className="shrink-0 rounded-xs border border-default bg-emphasized px-1.5 py-0.5 type-mono-xs text-subtle max-sm:hidden">
          {SHORTCUT}
        </kbd>
      )}
      <SignButton flow={command.flow} ready={box.ready} compact />
    </>
  );
}

export function CommandLine(props: Props) {
  const box = useCommandBox(props);
  const listId = useId();
  const highlighted = box.listShown
    ? highlightedIndex(box.box.highlight, box.hint.items.length)
    : -1;
  const { listShown } = box;
  useFocusShortcut(props.inputRef);

  return (
    <div className="flex flex-col gap-sm">
      <CommandInput command={props} box={box} listId={listId} highlighted={highlighted} />

      {props.landed}

      <SlotChips
        parsed={props.parsed}
        context={props.context}
        flow={props.flow}
        stepNumber={props.stepNumber}
        active={box.hint.active}
        route={props.route}
        onPlace={props.onPlace}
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
          enterSigns={enterOf(props, box).kind === "sign"}
          onPick={(item) => box.pick(item.insert)}
          onHover={(index) =>
            box.setBox((current) => ({ ...current, highlight: { kind: "moved", index } }))
          }
        />
      )}
    </div>
  );
}

const ROLE_UNDERLINE: Record<Role["kind"], string> = {
  verb: "decoration-(--content-muted)",
  unit: "decoration-(--content-muted)",
  word: "",
  slot: "decoration-(--content-muted)",
  extra: "decoration-(--content-feedback-danger) decoration-wavy",
};

/// The typed text drawn again, invisibly, so each word can carry an underline by its role and the
/// ghost starts where the text ends. The caret word's underline is the brand color. The words after
/// the first step have no role yet, because the first step becomes an earlier step before they plan.
function Overlay(props: {
  ref: RefObject<HTMLDivElement | null>;
  text: string;
  parsed: Parsed;
  commandEnd: number;
  hint: Hint;
  ghost: boolean;
}) {
  const words = wordsOf(props.text);
  const gaps = words.map((word, index) => props.text.slice(words[index - 1]?.end ?? 0, word.start));
  const roleOf = (word: Word, index: number): Role["kind"] =>
    word.start >= props.commandEnd ? "word" : (props.parsed.roles[index]?.kind ?? "extra");

  return (
    <div
      ref={props.ref}
      aria-hidden
      className={`pointer-events-none absolute inset-0 overflow-hidden pb-xs ${WRAP} ${TYPE}`}
    >
      {words.map((word, index) => {
        const role = roleOf(word, index);
        const active = word.start >= props.hint.start && word.end <= props.hint.end;
        return (
          <span key={word.start}>
            <span>{gaps[index]}</span>
            <span
              data-word
              className={`text-transparent underline decoration-2 underline-offset-6 ${active ? "decoration-(--content-brand)" : ROLE_UNDERLINE[role]}`}
            >
              {props.text.slice(word.start, word.end)}
            </span>
          </span>
        );
      })}
      <span className="text-transparent">{props.text.slice(words.at(-1)?.end ?? 0)}</span>
      {props.ghost && (
        <span data-ghost className="text-muted">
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
  context: CommandContext<WalletState>;
  highlight: number;
  /** The key that accepts the highlighted row, which the row names. */
  acceptKey: "Enter" | "Tab";
  /** Whether Enter signs the command instead of writing a row, which the header then says. */
  enterSigns: boolean;
  onPick: (item: Suggestion) => void;
  onHover: (index: number) => void;
}) {
  const { header, items } = props.hint;
  const headerId = `${props.id}-header`;
  const hints = useKeyboardHints();

  return (
    <div
      className={`${LIST_VARS} flex max-h-80 flex-col overflow-y-auto rounded-(--list-r) bg-floating p-(--list-pad) text-strong shadow-elevation-3 [--list-row-h:var(--size-control-lg)]`}
    >
      {header !== null && (
        <div id={headerId} className={GROUP_LABEL}>
          <span className="text-strong">{header.label}</span>
          {header.hint !== "" && <span> — {header.hint}</span>}
          {hints && props.enterSigns && (
            <span className="text-brand"> · Enter signs, Tab writes a row</span>
          )}
        </div>
      )}
      <PendingRows inputs={props.hint.pending} />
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
            {hints && (
              <kbd
                className={`shrink-0 rounded-xs border border-default px-1 type-body-xs text-subtle max-sm:hidden ${index === props.highlight ? "" : "invisible"}`}
              >
                {props.acceptKey}
              </kbd>
            )}
          </button>
        ))}
      </div>
    </div>
  );
}
