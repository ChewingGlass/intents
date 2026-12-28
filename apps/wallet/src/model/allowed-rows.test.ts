import { describe, expect, it } from "vitest";

import { CATALOG, STAKE, SWAP } from "@/test/catalog";
import { allowedRows } from "./allowed-rows";
import { familiesText } from "./publisher-catalog";

const titles = (rules: string[]) => allowedRows(rules, CATALOG).map((row) => row.title);

describe("the allowed rows of a scope", () => {
  it("reads a default scope as everything from its publishers", () => {
    const [row] = allowedRows(["org:chewing.glass"], CATALOG);

    expect(row?.title).toBe("Everything from chewing.glass");
    expect(row?.detail).toBe("6 actions today, and any that chewing.glass adds later.");
  });

  it("reads a custom scope in the words of its actions and providers", () => {
    expect(
      titles([
        `interface:${SWAP}@^1`,
        "impl:chewing.glass/orca.whirlpools.token.swap@1.2.0",
        `interface:${STAKE}@^1`,
      ])
    ).toEqual([
      "Swap … for …, from any provider",
      "Swap … for …, with Orca whirlpools only",
      "Stake … SOL with …, from any provider",
    ]);
  });

  it("shows a rule that names nothing published as its text", () => {
    const [row] = allowedRows(["interface:gone.com/x@^1", "not a rule"], CATALOG);

    expect(row).toMatchObject({ kind: "unknown", title: "interface:gone.com/x@^1" });
    expect(allowedRows(["org:later.com"], CATALOG)[0]?.detail).toContain("no publisher later.com");
  });

  it("names the families of a publisher", () => {
    const chewing = CATALOG.publishers.find((one) => one.name === "chewing.glass");

    expect(familiesText(chewing?.providers ?? [], CATALOG.actions)).toBe(
      "tokens, bunker settings and contacts and names"
    );
  });
});
