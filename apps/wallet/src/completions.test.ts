import { describe, expect, it } from "vitest";

import { complete } from "@/completions";
import { testWallet } from "@/test/wallet";

const WALLET = { kind: "wallet" } as const;

describe("complete", () => {
  it("fills two tokens in the order typed", () => {
    const [swap] = complete("swap 1 sol for usdc", testWallet(), WALLET);
    expect(swap?.slots).toMatchObject({ amount: "1", token: "SOL", toToken: "USDC" });
  });

  it("reads `buy` as a swap that receives the named coin", () => {
    const [buy] = complete("buy glas", testWallet(), WALLET);
    expect(buy?.action.id).toBe("swap");
    expect(buy?.slots).toMatchObject({ toToken: "GLAS" });
  });

  it("fills nothing that the words do not name", () => {
    const [send] = complete("send", testWallet(), WALLET);
    expect(send?.slots).not.toHaveProperty("token");
    expect(send?.slots).not.toHaveProperty("recipient");
  });

  it("lists the actions that take a token named first", () => {
    const ids = complete("usdc", testWallet(), WALLET).map((completion) => completion.action.id);
    expect(ids).toEqual(["send", "swap", "deposit", "withdraw"]);
  });

  it("reads a pair of tokens as a swap", () => {
    const completions = complete("sol to usdc", testWallet(), WALLET);
    expect(completions.map((completion) => completion.action.id)).toEqual(["swap", "stake"]);
    expect(completions[0]?.slots).toMatchObject({ token: "SOL", toToken: "USDC" });
  });

  it("reads a contact as a send to them", () => {
    const [send, ...rest] = complete("bob", testWallet(), WALLET);
    expect(send?.action.id).toBe("send");
    expect(send?.slots).toMatchObject({ recipient: "bob" });
    expect(rest).toEqual([]);
  });

  it("lists a provider's actions", () => {
    const ids = complete("kamino", testWallet(), WALLET).map((completion) => completion.action.id);
    expect(ids).toEqual(["deposit", "withdraw"]);
  });

  it("falls back to the actions that take any slot a word names", () => {
    const completions = complete("jito", testWallet(), WALLET);
    const stake = completions.find((completion) => completion.action.id === "stake");
    const send = completions.find((completion) => completion.action.id === "send");
    expect(stake?.slots).toEqual({ stakeWith: "Jito" });
    expect(send?.slots).toEqual({ token: "JitoSOL" });
  });
});
