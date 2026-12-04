import { describe, expect, it } from "vitest";

import { actionOf, EMPTY_SLOTS } from "@/data";
import { testWallet } from "@/test/wallet";
import { problemsOf } from "@/validate";

const slots = (filled: Partial<typeof EMPTY_SLOTS>) => ({ ...EMPTY_SLOTS, ...filled });

describe("problemsOf", () => {
  it("refuses a validator stake under devnet's 1 SOL minimum", () => {
    const problems = problemsOf(
      actionOf("stake"),
      slots({ amount: "0.5", stakeWith: "Validator vgcD…nWjG" }),
      testWallet()
    );
    expect(problems.amount).toMatch(/at least 1 SOL/);
  });

  it("keeps SOL back for rent and fees", () => {
    const problems = problemsOf(
      actionOf("send"),
      slots({ amount: "1.5", token: "SOL", recipient: "bob" }),
      testWallet()
    );
    expect(problems.amount).toMatch(/holds 1.49 SOL/);
  });

  it("accepts a complete send to a contact", () => {
    expect(
      problemsOf(
        actionOf("send"),
        slots({ amount: "1", token: "USDC", recipient: "bob" }),
        testWallet()
      )
    ).toEqual({});
  });

  it("refuses a launch symbol that the vault already holds", () => {
    const problems = problemsOf(
      actionOf("launch"),
      slots({ name: "Again", symbol: "GLAS", amount: "0.1", provider: "Pump.fun" }),
      testWallet()
    );
    expect(problems.symbol).toMatch(/already hold/);
  });
});
