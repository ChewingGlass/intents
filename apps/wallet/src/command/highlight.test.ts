import { describe, expect, it } from "vitest";

import { hintAt } from "@/command/suggest";
import { testContext } from "@/test/definitions";
import { type EnterState, enterResult, FIRST, steppedHighlight } from "./highlight";

const context = testContext();

const state = (
  text: string,
  preview: EnterState["preview"],
  overrides: Partial<EnterState> = {}
): EnterState => ({
  text,
  caret: text.length,
  hint: hintAt(text, text.length, context),
  highlight: FIRST,
  listShown: true,
  preview,
  ...overrides,
});

const inserted = (enter: EnterState) => {
  const result = enterResult(enter);
  return result.kind === "insert" ? result.insert : result.kind;
};

describe("enterResult", () => {
  it("accepts the first option in the middle of a command", () => {
    const enter = state("send 1 ", "incomplete");
    expect(enter.hint.items[0]?.label).toBe("SOL");
    expect(inserted(enter)).toBe(enter.hint.items[0]?.insert);
  });

  it("signs a ready command when the caret word is empty", () => {
    const enter = state("send 1 sol to bob ", "ready");
    expect(enter.hint.items.map((item) => item.label)).toContain("memo");
    expect(inserted(enter)).toBe("sign");
  });

  it("accepts a row that an arrow key moved to, even when the command is ready", () => {
    const enter = state("send 1 sol to bob ", "ready");
    const highlight = steppedHighlight(FIRST, enter.hint.items.length, 1);
    expect(inserted({ ...enter, highlight })).toBe("via ");
  });

  it("accepts the row that completes a partial caret word", () => {
    expect(inserted(state("send 1 sol to bob me", "ready"))).toBe("memo ");
  });

  it("waits for a command that is still planning, and accepts for one with a problem", () => {
    expect(inserted(state("send 1 sol to bob ", "planning"))).toBe("nothing");
    expect(inserted(state("send 1 sol to bob ", "problem"))).toBe("memo ");
  });

  it("accepts nothing from a list that the page does not show", () => {
    expect(inserted(state("send 1 ", "incomplete", { listShown: false }))).toBe("nothing");
  });
});

describe("steppedHighlight", () => {
  it("moves from the first row, and wraps at both ends", () => {
    expect(steppedHighlight(FIRST, 3, 1)).toEqual({ kind: "moved", index: 1 });
    expect(steppedHighlight(FIRST, 3, -1)).toEqual({ kind: "moved", index: 2 });
    expect(steppedHighlight({ kind: "moved", index: 2 }, 3, 1)).toEqual({
      kind: "moved",
      index: 0,
    });
  });
});
