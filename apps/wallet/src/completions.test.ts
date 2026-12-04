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
});
