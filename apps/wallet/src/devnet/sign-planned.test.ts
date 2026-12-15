import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { isPreviewExpired } from "@/devnet/errors";
import { type Planned, signPlanned } from "@/devnet/intent";
import type { Session } from "@/devnet/session";

const NOW_MS = Date.parse("2026-12-15T10:00:00Z");
const signing = vi.hoisted(() => ({ sign: vi.fn() }));

vi.mock("@/devnet/owner", () => ({
  signOwnerText: (...input: unknown[]) => signing.sign(...input),
}));

const session = { owner: { address: "Owner" } } as unknown as Session;

function plannedFor(seconds: number): Planned {
  const issuedAt = NOW_MS / 1000;
  return {
    text: { text: "text" },
    serviceChosen: { issuedAt, expiresAt: issuedAt + seconds, relayLamports: null },
  } as unknown as Planned;
}

beforeEach(() => {
  vi.useFakeTimers({ now: NOW_MS });
  signing.sign.mockReset();
});

afterEach(() => vi.useRealTimers());

describe("signing a planned text", () => {
  it("signs a text inside its window", async () => {
    signing.sign.mockResolvedValue({ signature: new Uint8Array() });

    await expect(signPlanned(plannedFor(60), session)).resolves.toBeDefined();
  });

  it("does not open the wallet for a text that already expired", async () => {
    const error = await signPlanned(plannedFor(-1), session).catch((caught) => caught);

    expect(isPreviewExpired(error)).toBe(true);
    expect(error.message).toBe("This preview expired. Refresh to get a new one.");
    expect(signing.sign).not.toHaveBeenCalled();
  });

  it("refuses a signature that returns after the window ended", async () => {
    signing.sign.mockImplementation(async () => {
      vi.setSystemTime(NOW_MS + 61_000);
      return { signature: new Uint8Array() };
    });

    const error = await signPlanned(plannedFor(60), session).catch((caught) => caught);

    expect(isPreviewExpired(error)).toBe(true);
    expect(error.message).toMatch(/expired while you were signing/);
  });
});
