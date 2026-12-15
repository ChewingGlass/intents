import { describe, expect, it } from "vitest";

import { canSign, changedLines, countdown, EXPIRING_SECONDS, validityAt } from "./validity";

const base = { expiresAt: 1000, nowMs: 0, refreshing: false, lateSignature: false };

describe("validityAt", () => {
  it("is fresh, then expiring, then expired", () => {
    expect(validityAt(base)).toEqual({ kind: "fresh", secondsLeft: 1000 });
    expect(validityAt({ ...base, nowMs: (1000 - EXPIRING_SECONDS) * 1000 })).toEqual({
      kind: "expiring",
      secondsLeft: EXPIRING_SECONDS,
    });
    expect(validityAt({ ...base, nowMs: 1_000_000 })).toEqual({ kind: "expired", late: false });
  });

  it("is expired and late after a refused signature, and refreshing during a refresh", () => {
    expect(validityAt({ ...base, lateSignature: true })).toEqual({ kind: "expired", late: true });
    expect(validityAt({ ...base, nowMs: 2_000_000, refreshing: true })).toEqual({
      kind: "refreshing",
    });
  });

  it("allows a signature only while the text is valid", () => {
    expect(canSign(validityAt(base))).toBe(true);
    expect(canSign({ kind: "expired", late: false })).toBe(false);
    expect(canSign({ kind: "refreshing" })).toBe(false);
  });
});

describe("text helpers", () => {
  it("writes minutes and seconds", () => {
    expect(countdown(272)).toBe("4:32");
    expect(countdown(5)).toBe("0:05");
  });

  it("lists the new lines and ignores the validity and nonce lines", () => {
    const before = "Send 1 SOL\nMinimum: 10 USDC\nValid: a to b\nNonce: 1";
    const after = "Send 1 SOL\nMinimum: 9 USDC\nValid: c to d\nNonce: 2";

    expect(changedLines(before, after)).toEqual(["Minimum: 9 USDC"]);
  });
});

describe("validityAt against a chain clock behind wall time", () => {
  const wallMs = 1_000_000;
  const chainMs = wallMs - 60_000;
  const window = { expiresAt: chainMs / 1000 + 120, refreshing: false, lateSignature: false };

  it("counts a 120-second text from 2:00", () => {
    expect(validityAt({ ...window, nowMs: chainMs })).toEqual({ kind: "fresh", secondsLeft: 120 });
  });

  it("does not expire when 60 seconds of wall time pass", () => {
    expect(validityAt({ ...window, nowMs: chainMs + 60_000 })).toEqual({
      kind: "expiring",
      secondsLeft: 60,
    });
  });
});

describe("validityAt without chain time", () => {
  const unknown = { ...base, nowMs: null };

  it("shows no countdown and still lets the owner sign", () => {
    expect(validityAt(unknown)).toEqual({ kind: "untimed" });
    expect(canSign(validityAt(unknown))).toBe(true);
  });

  it("still reports a refused signature", () => {
    expect(validityAt({ ...unknown, lateSignature: true })).toEqual({
      kind: "expired",
      late: true,
    });
  });
});
