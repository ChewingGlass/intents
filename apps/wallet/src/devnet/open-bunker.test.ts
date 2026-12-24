import { readFileSync } from "node:fs";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { landedRules } from "@/devnet/open-bunker";
import { REGISTRY } from "@/devnet/registry-labels";
import { readAccount } from "@/devnet/rpc";

vi.mock("@/devnet/rpc", () => ({
  readAccount: vi.fn(),
  rentExemption: vi.fn(),
  sleep: vi.fn(async () => undefined),
}));

const scope = Uint8Array.from(
  readFileSync(new URL("../../../../fixtures/accounts/registry-scope.hex", import.meta.url), "utf8")
    .trim()
    .match(/../g)
    ?.map((pair) => Number.parseInt(pair, 16)) ?? []
);

beforeEach(() => vi.mocked(readAccount).mockReset());

describe("the rules of a new own scope", () => {
  it("are read once the account exists", async () => {
    vi.mocked(readAccount)
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce(null)
      .mockResolvedValue({ owner: REGISTRY, data: scope });

    expect(await landedRules("scope")).toEqual([
      "org:solana.org",
      "interface:chewing.glass/token.transfer@^1",
    ]);
    expect(readAccount).toHaveBeenCalledTimes(4);
  });

  it("fail at once when the account is invalid", async () => {
    vi.mocked(readAccount).mockResolvedValue({ owner: REGISTRY, data: new Uint8Array(10) });

    await expect(landedRules("scope")).rejects.toThrow(/scope account is invalid/);
    expect(readAccount).toHaveBeenCalledTimes(2);
  });
});
