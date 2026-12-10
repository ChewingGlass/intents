import { toBase64 } from "@sdp/intents-client/encoding";
import { describe, expect, it, vi } from "vitest";

import { BUNKER_PROGRAM } from "@/data";
import { mlDsa44KeyRegistered } from "@/devnet/ml-dsa-44-key-account";

const chain = vi.hoisted(() => ({ length: 0 }));

vi.mock("@/devnet/bunker", () => ({ ownerKeyAccount: async () => "key-account" }));

vi.mock("@/devnet/rpc", () => ({
  accountInfo: async () => ({
    owner: BUNKER_PROGRAM,
    lamports: 1,
    data: [toBase64(new Uint8Array(chain.length)), "base64"],
  }),
}));

const OWNER = "11111111111111111111111111111111";

describe("mlDsa44KeyRegistered", () => {
  it("accepts a complete key that lists its bunkers", async () => {
    chain.length = 21_864 + 32;
    expect(await mlDsa44KeyRegistered(OWNER)).toBe(true);
  });

  it("refuses a registration that has not finished", async () => {
    chain.length = 21_864 - 64;
    expect(await mlDsa44KeyRegistered(OWNER)).toBe(false);
  });
});
