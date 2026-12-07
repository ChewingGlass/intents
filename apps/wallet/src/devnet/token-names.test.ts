import type { Offered } from "@sdp/intents-command/model/offered";
import { COIN_MINT, USDC_MINT } from "@sdp/intents-command/test/wallet";
import { describe, expect, it, vi } from "vitest";

import { tokenInfo, tokenNames } from "@/devnet/token-names";

const LISTED = vi.hoisted(() => new Map<string, string>());
const SYMBOLS = vi.hoisted(() => new Map<string, string>());

vi.mock("@/devnet/kept", () => ({ keptValue: () => null, keepValue: () => undefined }));
vi.mock("@sdp/intents-command/model/offered", () => ({ labelsOfKind: () => LISTED }));
vi.mock("@/devnet/reads", () => ({
  offeredRead: () => ({}),
  readApplying: async (_read: unknown, { mint }: { mint: string }) => ({
    implementation: "chewing.glass/token2022.metadata@1.0.0",
    outputs: { name: "Token", symbol: SYMBOLS.get(mint) ?? "", uri: "", collectible: false },
  }),
}));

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

describe("tokenNames", () => {
  const symbolsOf = async (
    symbols: Record<string, string>,
    listed: Record<string, string> = {}
  ) => {
    SYMBOLS.clear();
    LISTED.clear();
    for (const [mint, symbol] of Object.entries(symbols)) SYMBOLS.set(mint, symbol);
    for (const [mint, label] of Object.entries(listed)) LISTED.set(mint, label);

    const names = await tokenNames({} as Offered, Object.keys(symbols));
    return Object.keys(symbols).map((mint) => names.info(mint, 6).symbol);
  };

  it("shows a token's metadata symbol when no other token claims it", async () => {
    expect(await symbolsOf({ [COIN_MINT]: "BNKR", [USDC_MINT]: "USDC" })).toEqual(["BNKR", "USDC"]);
  });

  it("shows each mint when two tokens claim the same symbol", async () => {
    expect(await symbolsOf({ [COIN_MINT]: "BNKR", [USDC_MINT]: "BNKR" })).toEqual([
      COIN_MINT,
      USDC_MINT,
    ]);
  });

  it("shows a list's label first, and the mint of a token whose symbol the list holds", async () => {
    expect(
      await symbolsOf({ [COIN_MINT]: "USDC", [USDC_MINT]: "Fake" }, { [USDC_MINT]: "USDC" })
    ).toEqual([COIN_MINT, "USDC"]);
  });
});
