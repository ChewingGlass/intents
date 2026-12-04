import { describe, expect, it } from "vitest";

import { browse, HISTORY_LIMIT, parseHistory, withCommand } from "@/command/history";

describe("history", () => {
  it("adds a command first and moves a repeat to the front", () => {
    expect(withCommand(["b", "a"], "a ")).toEqual(["a", "b"]);
  });

  it("ignores an empty command", () => {
    expect(withCommand(["a"], "  ")).toEqual(["a"]);
  });

  it("keeps the last 50 commands", () => {
    const full = Array.from({ length: HISTORY_LIMIT }, (_, index) => `cmd ${index}`);
    const next = withCommand(full, "new");
    expect(next).toHaveLength(HISTORY_LIMIT);
    expect(next[0]).toBe("new");
    expect(next).not.toContain(`cmd ${HISTORY_LIMIT - 1}`);
  });

  it("walks back and forward, and stops at both ends", () => {
    const history = ["c", "b", "a"];
    expect(browse(history, -1, 1)).toBe(0);
    expect(browse(history, 2, 1)).toBe(2);
    expect(browse(history, 0, -1)).toBe(-1);
    expect(browse(history, -1, -1)).toBe(-1);
  });

  it("reads only a list of strings from storage", () => {
    expect(parseHistory(null)).toEqual([]);
    expect(parseHistory("not json")).toEqual([]);
    expect(parseHistory('{"a":1}')).toEqual([]);
    expect(parseHistory('["a", 2, "b"]')).toEqual(["a", "b"]);
  });
});
