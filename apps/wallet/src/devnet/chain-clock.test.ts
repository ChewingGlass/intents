import { toBase64 } from "@intents/client/encoding";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { chainNowMs, syncChainClock, unixTimestampOf } from "@/devnet/chain-clock";

const rpc = vi.hoisted(() => ({ accountInfo: vi.fn() }));
vi.mock("@/devnet/rpc", () => ({
  accountInfo: (...input: unknown[]) => rpc.accountInfo(...input),
}));

const WALL_MS = Date.parse("2026-12-15T10:00:00Z");

function clockData(unixTimestamp: number): Uint8Array {
  const data = new Uint8Array(40);
  new DataView(data.buffer).setBigInt64(32, BigInt(unixTimestamp), true);

  return data;
}

beforeEach(() => {
  vi.useFakeTimers({ now: WALL_MS });
  rpc.accountInfo.mockReset();
});

afterEach(() => vi.useRealTimers());

describe("the chain clock", () => {
  it("reads unix_timestamp from the Clock sysvar data", () => {
    expect(unixTimestampOf(clockData(1_765_000_000))).toBe(1_765_000_000);
    expect(unixTimestampOf(new Uint8Array(39))).toBeNull();
  });

  it("keeps the offset of a chain 60 seconds behind wall time", async () => {
    rpc.accountInfo.mockResolvedValue({
      data: [toBase64(clockData(WALL_MS / 1000 - 60)), "base64"],
    });

    await syncChainClock();
    expect(chainNowMs()).toBe(WALL_MS - 60_000);

    vi.setSystemTime(WALL_MS + 10_000);
    expect(chainNowMs()).toBe(WALL_MS - 50_000);
  });

  it("knows no chain time after a failed read", async () => {
    rpc.accountInfo.mockResolvedValue({ data: [toBase64(clockData(WALL_MS / 1000)), "base64"] });
    await syncChainClock();

    rpc.accountInfo.mockRejectedValue(new Error("down"));
    await syncChainClock();

    expect(chainNowMs()).toBeNull();
  });

  it("knows no chain time when the account is missing or malformed", async () => {
    rpc.accountInfo.mockResolvedValue(null);
    await syncChainClock();
    expect(chainNowMs()).toBeNull();

    rpc.accountInfo.mockResolvedValue({ data: [toBase64(new Uint8Array(3)), "base64"] });
    await syncChainClock();
    expect(chainNowMs()).toBeNull();
  });
});
