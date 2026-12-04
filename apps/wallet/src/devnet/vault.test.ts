import { describe, expect, it } from "vitest";

import { tokenInfo } from "@/devnet/vault";
import { COIN_MINT } from "@/test/wallet";

describe("tokenInfo", () => {
  const names = new Map([[COIN_MINT, { name: "Totally USDC", symbol: "USDC" }]]);

  it("keeps an unlisted token's symbol when nothing else claims it", () => {
    expect(tokenInfo(COIN_MINT, 6, names, new Set()).symbol).toBe("USDC");
  });

  it("shows the whole mint when a listed token or another holding claims the symbol", () => {
    expect(tokenInfo(COIN_MINT, 6, names, new Set(["USDC"])).symbol).toBe(COIN_MINT);
  });
});
