import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { SOL } from "@/tokens";
import { BalanceCards } from "./Overview";
import { testWallet } from "./test/wallet";

describe("BalanceCards", () => {
  it("shows every digit of the balances that a person holds", () => {
    const wallet = testWallet({
      holdings: [{ ...SOL, amount: 1.2867, units: "1286700001" }],
      stakes: [{ id: "s", account: "a", vote: "v", amount: 1234.123456789, status: "active" }],
    });
    const html = renderToStaticMarkup(<BalanceCards wallet={wallet} />);

    expect(html).toContain("1.286700001 SOL");
    expect(html).toContain("1,234.123456789 SOL");
  });
});
