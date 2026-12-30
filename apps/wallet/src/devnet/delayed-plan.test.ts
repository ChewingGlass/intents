import { beforeEach, describe, expect, it, vi } from "vitest";

import type { Session } from "@/devnet/session";
import type { GuardSchedule } from "@/model/guard-schedule";

const HOUR = 3600;
const NOW = 1_000_000;

const read = vi.fn<() => Promise<GuardSchedule | null>>();
vi.mock("@/devnet/guard-schedule", () => ({ readGuardSchedule: () => read() }));

const steps = vi.fn(
  async (): Promise<{ action: string | null; interfaceKey: string }[]> => [
    { action: "AAEC", interfaceKey: "labels" },
  ]
);
vi.mock("@/devnet/verifier", () => ({ guardStepsOf: () => steps() }));

vi.mock("@/devnet/chain-clock", () => ({ chainOrWallNowMs: () => NOW * 1000 }));

const session = {
  wallet: { vault: "vault", scope: { kind: "own", address: "own" } },
} as unknown as Session;

const label = {
  interface: "solana.org/labels.add@1.2.0",
  implementation: "solana.org/intents.labels.add@1.1.5",
  inputs: {},
};

const schedule = (overrides: Partial<GuardSchedule> = {}): GuardSchedule => ({
  scope: "own",
  guarded: true,
  timings: [{ interfaceKey: "labels", delaySeconds: HOUR, cooldownSeconds: 0, delaySince: 0 }],
  entries: [],
  cooldowns: [],
  ...overrides,
});

describe("delayCheck", () => {
  beforeEach(() => read.mockResolvedValue(schedule()));

  it("schedules a delayed action that has no schedule", async () => {
    const { delayCheck } = await import("@/devnet/delayed-plan");

    expect(await delayCheck([label], session, 0)).toEqual({
      kind: "schedule",
      action: { intents: [label], delaySeconds: HOUR, scope: "own" },
    });
  });

  it("runs an action whose wait passed, and refuses one that still waits", async () => {
    const { delayCheck } = await import("@/devnet/delayed-plan");
    const entry = (at: number) => [{ action: "AAEC", at }];

    read.mockResolvedValue(schedule({ entries: entry(0) }));
    expect(await delayCheck([label], session, 0)).toEqual({
      kind: "ready",
      waited: { delaySeconds: HOUR },
    });

    read.mockResolvedValue(schedule({ entries: entry(NOW - 60) }));
    await expect(delayCheck([label], session, 0)).rejects.toThrow(
      /This action is scheduled. It is ready at/
    );
  });

  it("refuses a schedule made before the wait was set or made longer", async () => {
    const { delayCheck } = await import("@/devnet/delayed-plan");
    const timings = [
      { interfaceKey: "labels", delaySeconds: HOUR, cooldownSeconds: 0, delaySince: NOW - 10 },
    ];

    read.mockResolvedValue(
      schedule({ timings, entries: [{ action: "AAEC", at: NOW - 2 * HOUR }] })
    );
    await expect(delayCheck([label], session, 0)).rejects.toThrow(/Cancel it under Waiting/);
  });

  it("refuses a schedule that the guard or the page could not keep", async () => {
    const { delayCheck } = await import("@/devnet/delayed-plan");

    await expect(delayCheck([label, label], session, 0)).rejects.toThrow(
      /Schedule that action on its own/
    );
    await expect(delayCheck([label], session, 1)).rejects.toThrow(/new key/);

    const entries = Array.from({ length: 256 }, (_, index) => ({ action: `other${index}`, at: 0 }));
    read.mockResolvedValueOnce(schedule({ entries }));
    await expect(delayCheck([label], session, 0)).rejects.toThrow(/most waiting actions/);

    steps.mockResolvedValueOnce([{ action: null, interfaceKey: "labels" }]);
    await expect(delayCheck([label], session, 0)).rejects.toThrow(
      /uses the result of an earlier step/
    );
  });

  it("checks nothing without a delay, a guard or exact versions", async () => {
    const { delayCheck } = await import("@/devnet/delayed-plan");
    steps.mockClear();

    read.mockResolvedValue(null);
    expect(await delayCheck([label], session, 0)).toEqual({ kind: "none" });

    read.mockResolvedValue(schedule());
    const ranged = { ...label, interface: "solana.org/labels.add@^1" };
    expect(await delayCheck([ranged], session, 0)).toEqual({ kind: "none" });
    expect(steps).not.toHaveBeenCalled();

    steps.mockResolvedValueOnce([{ action: "AAEC", interfaceKey: "sends" }]);
    expect(await delayCheck([label], session, 0)).toEqual({ kind: "none" });
  });
});
