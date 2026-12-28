// @vitest-environment jsdom

import type { CommandContext } from "@intents/command/context";
import { parse } from "@intents/command/parse";
import { OFFERED, testContext } from "@intents/command/test/definitions";
import { wordsOf } from "@intents/command/words";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useRef, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { CommandLine, ghostMovesWords } from "@/CommandLine";
import type { Flow } from "@/Flow";
import { installDomStubs } from "@/test/dom";
import { testWallet } from "@/test/wallet";

vi.mock("@/devnet/verifier", () => ({}));

const FLOW: Flow = {
  phase: "draft",
  preview: { kind: "incomplete" },
  matches: new Map(),
  fit: null,
  quotes: { command: "", inputs: new Map() },
  lookups: { command: "", state: { kind: "none" } } as never,
  probes: null,
  signature: undefined,
  signingFailure: null,
  validity: null,
  changes: null,
  refresh: () => undefined,
  sign: () => false,
  reset: () => undefined,
};

const SEND = "send 20.2 BNKR to PQC Vault ";

const calls = { sign: vi.fn(() => true), refresh: vi.fn() };

function Harness(props: { validity: Flow["validity"] }) {
  const [text, setText] = useState(SEND);
  const input = useRef<HTMLTextAreaElement>(null);
  const base = testContext({}, { kind: "wallet" }, new Map(), [], OFFERED);
  const context = { ...base, wallet: testWallet({ offered: OFFERED }) } as CommandContext;
  const flow: Flow = {
    ...FLOW,
    preview: { kind: "ready" } as never,
    validity: props.validity,
    sign: calls.sign,
    refresh: calls.refresh,
  };

  return (
    <CommandLine
      inputRef={input}
      text={text}
      parsed={parse(wordsOf(text), context)}
      context={context as never}
      flow={flow}
      history={[]}
      placement={null}
      placeholder=""
      commandEnd={text.length}
      stepNumber={null}
      onText={setText}
      onPlace={(next) => setText(next.text)}
      onEscape={() => setText("")}
      landed={null}
      route={null}
    />
  );
}

beforeEach(() => {
  installDomStubs();
  calls.sign.mockClear();
  calls.refresh.mockClear();
});
afterEach(cleanup);

function pressEnter(validity: Flow["validity"]): HTMLTextAreaElement {
  render(<Harness validity={validity} />);
  const area = screen.getByRole("combobox", { name: "Command" }) as HTMLTextAreaElement;
  area.focus();
  area.setSelectionRange(SEND.length, SEND.length);
  fireEvent.select(area);
  fireEvent.keyDown(area, { key: "Enter" });

  return area;
}

describe("a click outside the box", () => {
  const listShown = () => screen.queryByRole("listbox") !== null;
  const openList = () => {
    render(
      <>
        <Harness validity={null} />
        <button type="button">Approve</button>
      </>
    );
    const area = screen.getByRole("combobox", { name: "Command" });
    act(() => area.focus());
    fireEvent.change(area, { target: { value: "send " } });
    expect(listShown()).toBe(true);
    return screen.getByRole("button", { name: "Approve" });
  };
  const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 5)));

  it("keeps the list until the pointer lifts, so the clicked button does not move", async () => {
    const button = openList();

    fireEvent.pointerDown(button);
    act(() => button.focus());
    await settle();
    expect(listShown()).toBe(true);

    fireEvent.pointerUp(button);
    await settle();
    expect(listShown()).toBe(false);
  });

  it("closes the list when the focus leaves without a pointer", async () => {
    const button = openList();

    act(() => button.focus());
    await settle();

    expect(listShown()).toBe(false);
  });
});

describe("Enter on a shown preview", () => {
  it("refreshes an expired preview and does not insert the memo suggestion", () => {
    const area = pressEnter({ kind: "expired", late: false });

    expect(calls.refresh).toHaveBeenCalledTimes(1);
    expect(calls.sign).not.toHaveBeenCalled();
    expect(area.value).toBe(SEND);
  });

  it("does nothing while the preview refreshes", () => {
    const area = pressEnter({ kind: "refreshing" });

    expect(calls.refresh).not.toHaveBeenCalled();
    expect(calls.sign).not.toHaveBeenCalled();
    expect(area.value).toBe(SEND);
  });

  it("signs a fresh preview", () => {
    const area = pressEnter({ kind: "fresh", secondsLeft: 100 });

    expect(calls.sign).toHaveBeenCalledTimes(1);
    expect(calls.refresh).not.toHaveBeenCalled();
    expect(area.value).toBe(SEND);
  });
});

describe("then in the list", () => {
  it("offers then after a whole command, and Tab writes it with the caret after it", () => {
    render(<Harness validity={null} />);
    const area = screen.getByRole("combobox", { name: "Command" }) as HTMLTextAreaElement;
    act(() => area.focus());
    area.setSelectionRange(SEND.length, SEND.length);
    fireEvent.select(area);

    expect(screen.getByRole("option", { name: /^then/ })).toBeTruthy();

    fireEvent.change(area, { target: { value: `${SEND}th` } });
    fireEvent.keyDown(area, { key: "Tab" });

    expect(area.value).toBe(`${SEND}then `);
    expect(area.selectionStart).toBe(area.value.length);
    expect(calls.sign).not.toHaveBeenCalled();
  });
});

describe("the ghost text", () => {
  const rects = (...widths: number[]) =>
    widths.map((width, line) => ({ top: line * 24, left: 0, width })) as unknown as DOMRectList;

  const overlayWith = (moved: boolean) => {
    const overlay = document.createElement("div");
    const word = document.createElement("span");
    const ghost = document.createElement("span");
    word.dataset.word = "";
    ghost.dataset.ghost = "";
    overlay.append(word, ghost);
    vi.spyOn(word, "getClientRects").mockImplementation(() =>
      moved && !ghost.hidden ? rects(60, 40) : rects(100)
    );
    return { overlay, ghost };
  };

  it("moves a word when the word breaks at another place with the ghost after it", () => {
    const { overlay, ghost } = overlayWith(true);

    expect(ghostMovesWords(overlay, ghost)).toBe(true);
  });

  it("moves no word when each word keeps its place", () => {
    const { overlay, ghost } = overlayWith(false);

    expect(ghostMovesWords(overlay, ghost)).toBe(false);
    expect(ghost.hidden).toBe(false);
  });
});
