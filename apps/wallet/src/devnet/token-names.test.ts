import { COIN_MINT } from "@sdp/intents-command/test/wallet";
import { describe, expect, it } from "vitest";

import { tokenInfo } from "@/devnet/token-names";

describe("tokenInfo", () => {
  const metadata = {
    name: "Totally USDC",
    symbol: "USDC",
    uri: "",
    collectible: false,
    source: "chewing.glass/token2022.metadata@^1",
  };

  it("keeps a token's own symbol when nothing else claims it", () => {
    expect(tokenInfo(COIN_MINT, 6, undefined, metadata, new Set()).symbol).toBe("USDC");
  });

  it("shows the whole mint when a list or another token claims the symbol", () => {
    expect(tokenInfo(COIN_MINT, 6, undefined, metadata, new Set(["USDC"])).symbol).toBe(COIN_MINT);
  });

  it("takes a chosen list's label first", () => {
    expect(tokenInfo(COIN_MINT, 6, "GLAS", metadata, new Set(["GLAS"])).symbol).toBe("GLAS");
  });
});
