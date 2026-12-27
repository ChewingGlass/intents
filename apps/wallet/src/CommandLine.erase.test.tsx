// @vitest-environment jsdom

import type { CommandContext } from "@intents/command/context";
import { quotesWanted } from "@intents/command/fill/quote-reads";
import { type Parsed, parse } from "@intents/command/parse";
import { commandQuoteKey, type Quotes } from "@intents/command/quotes";
import { OFFERED, testContext } from "@intents/command/test/definitions";
import { wordsOf } from "@intents/command/words";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useRef, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { CommandLine } from "@/CommandLine";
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

function quotesFor(parsed: Parsed, context: CommandContext): Quotes | null {
  if (!quotesWanted(parsed, context)) return null;

  const quoted = (text: string) =>
    ({ kind: "quoted", text, decimals: 9, bound: "unordered", source: "test" }) as const;
  return {
    command: commandQuoteKey(parsed),
    inputs: new Map([
      ["mintRent", quoted("0.0015")],
      ["maxCost", quoted("0.002")],
    ]),
  };
}

const seen: string[] = [];

function Harness() {
  const [text, setText] = useState("");
  const input = useRef<HTMLTextAreaElement>(null);
  const base = testContext({}, { kind: "wallet" }, new Map(), [], OFFERED);
  const context = { ...base, wallet: testWallet({ offered: OFFERED }) } as CommandContext;
  const first = parse(wordsOf(text), context);
  const quotes = quotesFor(first, context);
  const withQuotes = quotes === null ? context : { ...context, quotes };
  const parsed = parse(wordsOf(text), withQuotes);
  seen.push(text);

  return (
    <CommandLine
      inputRef={input}
      text={text}
      parsed={parsed}
      context={withQuotes as never}
      flow={FLOW}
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
  seen.length = 0;
});
afterEach(cleanup);

function box(): HTMLTextAreaElement {
  return screen.getByRole("combobox", { name: "Command" }) as HTMLTextAreaElement;
}

function typeInto(value: string, caret = value.length) {
  const area = box();
  fireEvent.change(area, { target: { value } });
  area.setSelectionRange(caret, caret);
  fireEvent.select(area);
}

function shown(): string {
  return document.body.textContent ?? "";
}

describe("erasing an auto-filled slot", () => {
  it("keeps the text the person leaves, and writes it again once", () => {
    render(<Harness />);
    const area = box();
    area.focus();
    typeInto("create token Glass GLS https://example.com/glass.json 1000 ");
    fireEvent.keyDown(area, { key: "Tab" });
    const filled = area.value;
    expect(filled).toMatch(/mint rent \S+ $/);
    const value = /mint rent (\S+) $/.exec(filled)?.[1] ?? "";

    let text = filled;
    while (text.length > filled.length - value.length - 1) {
      text = text.slice(0, -1);
      typeInto(text);
      expect(area.value).toBe(text);
      expect(area.value).not.toMatch(/NaN|undefined/);
    }
    expect(area.value).toBe(filled.slice(0, filled.length - value.length - 1));

    typeInto(`${area.value} 7`.replace("  ", " "));
    expect(area.value).toMatch(/mint rent 7$/);
    expect(area.value).not.toMatch(/NaN|undefined/);
  });

  it("keeps a later filled slot while the caret erases the one before it", () => {
    render(<Harness />);
    const area = box();
    area.focus();
    typeInto("create token Glass GLS https://example.com/glass.json 1000 ");
    fireEvent.keyDown(area, { key: "Tab" });
    typeInto(`${area.value}`);
    fireEvent.keyDown(area, { key: "Tab" });
    const full = area.value;
    expect(full).toMatch(/mint rent \S+ max cost \S+ $/);

    const start = full.indexOf("mint rent ") + "mint rent ".length;
    let text = full;
    let caret = text.indexOf(" max cost");
    const trail: string[] = [];
    while (caret > start) {
      text = text.slice(0, caret - 1) + text.slice(caret);
      caret -= 1;
      typeInto(text, caret);
      trail.push(`${area.value}|${area.selectionStart}`);
      expect(area.value).toBe(text);
      expect(area.selectionStart).toBe(caret);
      expect(shown()).not.toMatch(/NaN|undefined/);
    }

    for (const digit of "0.5") {
      text = text.slice(0, caret) + digit + text.slice(caret);
      caret += 1;
      typeInto(text, caret);
      expect(area.value).toBe(text);
      expect(area.selectionStart).toBe(caret);
      expect(shown()).not.toMatch(/NaN|undefined/);
    }
    expect(trail.length).toBeGreaterThan(3);
  });
});
