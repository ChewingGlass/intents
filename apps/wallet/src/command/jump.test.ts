import { describe, expect, it } from "vitest";

import { hintAt } from "@/command/suggest";
import { testContext } from "@/test/definitions";
import { slotPlacement } from "./jump";
import { parse } from "./parse";
import { wordsOf } from "./words";

const context = testContext();
const placed = (text: string, key: string) => {
  const placement = slotPlacement(parse(wordsOf(text), context), key);
  return { text: placement?.text ?? "", caret: placement?.caret ?? -1 };
};
const slotAtCaret = (text: string, key: string) => {
  const placement = placed(text, key);
  return hintAt(placement.text, placement.caret, context, key).active;
};

describe("slotPlacement", () => {
  it("puts the caret in an empty word where an empty earlier slot goes", () => {
    const placement = placed("swap sol for usdc", "amount");
    expect(placement).toEqual({ text: "swap  SOL for USDC", caret: 5 });
    expect(slotAtCaret("swap sol for usdc", "amount")).toEqual({ kind: "slot", key: "amount" });
  });

  it("fills the chosen slot even when an earlier slot is empty", () => {
    const placement = placed("swap ", "sell");
    const hint = hintAt(placement.text, placement.caret, context, "sell");
    expect(hint.active).toEqual({ kind: "slot", key: "sell" });
    expect(hint.items[0]?.insert).toBe("SOL for ");
  });

  it("puts the caret after the filler words of an empty later slot", () => {
    expect(placed("swap ", "buy")).toEqual({ text: "swap for ", caret: 9 });
    expect(placed("swap 1 sol", "buy")).toEqual({ text: "swap 1 SOL for ", caret: 15 });
  });

  it("puts the caret before the value of a filled slot, so the list offers every value", () => {
    const placement = placed("send 1 sol to bob", "mint");
    expect(placement).toEqual({ text: "send 1 SOL to bob", caret: 7 });
    const hint = hintAt(placement.text, placement.caret, context);
    expect(hint.active).toEqual({ kind: "slot", key: "mint" });
    expect(hint.items.map((item) => item.label)).toEqual(["SOL", "USDC", "GLAS"]);
  });

  it("keeps the options that the command sets", () => {
    expect(placed('send 1 sol to bob memo "hi there"', "to").text).toBe(
      'send 1 SOL to bob memo "hi there"'
    );
    expect(placed("send 1 sol to bob memo none", "memo")).toEqual({
      text: "send 1 SOL to bob memo none",
      caret: 23,
    });
  });
});
