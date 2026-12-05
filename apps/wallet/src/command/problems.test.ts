import { describe, expect, it } from "vitest";

import { parse } from "@/command/parse";
import { checked } from "@/command/problems";
import { wordsOf } from "@/command/words";
import { testContext } from "@/test/definitions";

const check = (text: string) => {
  const context = testContext();
  return checked(parse(wordsOf(text), context), context);
};

describe("problems", () => {
  it("finds an amount above the balance of a mint that the action sends", () => {
    expect(check("send 30 usdc to bob").problems).toEqual({ amount: "more than the 20 USDC held" });
    expect(check("send 20 usdc to bob").problems).toEqual({});
    expect(check("send all usdc to bob").problems).toEqual({});
  });

  it("finds a mint that the action sends but the acting address does not hold", () => {
    expect(check("send 1 msol to bob").problems).toEqual({ mint: "you hold no msol" });
    expect(check("send 1 usdc to bob").problems).toEqual({});
  });

  it("finds a value that fails its type", () => {
    expect(check("send 1 usdc to carol").problems).toEqual({
      to: "carol is no contact or address",
    });
    expect(check("send x usdc to bob").problems).toEqual({
      amount: "an amount is a number, such as 1.5, or all",
    });
    expect(check("mint collectible Glass with metadata glass.json").problems).toEqual({
      uri: "a URL, such as https://example.com/token.json",
    });
    expect(
      check(`mint collectible Glass with metadata https://a.b/${"x".repeat(200)}`).problems
    ).toEqual({
      uri: "at most 200 characters",
    });
    expect(
      check("create token G G with metadata https://a.b/t.json and mint 5 decimals 300").problems
    ).toEqual({
      decimals: "at most 255",
    });
  });

  it("lists the required slots that hold nothing yet", () => {
    expect(check("send 1 usdc").missing).toEqual(["to"]);
    expect(check("send 1 usdc to bob").missing).toEqual([]);
  });
});
