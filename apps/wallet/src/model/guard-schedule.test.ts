import { describe, expect, it } from "vitest";

import {
  cooldownEnd,
  type GuardSchedule,
  hasFreeSlot,
  type RememberedAction,
  stepWait,
  stillRemembered,
  waitingRows,
  waitSentence,
} from "@/model/guard-schedule";

const HOUR = 3600;
const MONTH = 30 * 24 * HOUR;

const schedule = (overrides: Partial<GuardSchedule> = {}): GuardSchedule => ({
  scope: "scope",
  timings: [
    { interfaceKey: "labels", delaySeconds: HOUR, cooldownSeconds: 0 },
    { interfaceKey: "sends", delaySeconds: 24 * HOUR, cooldownSeconds: 600 },
  ],
  slots: [],
  cooldowns: [],
  capacity: 16,
  ...overrides,
});

const remembered = (digest: string, scheduledAt: number): RememberedAction => ({
  digest,
  display: `Label ${digest}`,
  intents: [],
  delaySeconds: HOUR,
  scheduledAt,
  expiresAt: scheduledAt + MONTH,
});

describe("stepWait", () => {
  const labels = { digest: "d1", interfaceKey: "labels" };

  it("reads an interface without a timing as undelayed", () => {
    expect(stepWait(schedule(), { digest: "d1", interfaceKey: "other" }, 0)).toEqual({
      kind: "undelayed",
    });
  });

  it("follows a schedule from its start through its wait to its end", () => {
    const slots = [{ digest: "d1", at: 1000, expiresAt: 1000 + MONTH }];
    const held = schedule({ slots });
    const window = { delaySeconds: HOUR, readyAt: 1000 + HOUR, expiresAt: 1000 + MONTH };

    expect(stepWait(schedule(), labels, 1000)).toEqual({ kind: "unscheduled", delaySeconds: HOUR });
    expect(stepWait(held, labels, 1000 + HOUR - 1)).toEqual({ kind: "waiting", ...window });
    expect(stepWait(held, labels, 1000 + HOUR)).toEqual({ kind: "ready", ...window });
    expect(stepWait(held, labels, 1000 + MONTH)).toEqual({
      kind: "unscheduled",
      delaySeconds: HOUR,
    });
  });

  it("names a schedule that ends before its wait as one that can never run", () => {
    const slots = [{ digest: "d1", at: 1000, expiresAt: 1000 + 60 }];

    expect(stepWait(schedule({ slots }), labels, 1010).kind).toBe("stranded");
  });
});

describe("the counter's slots", () => {
  it("count an expired slot as free", () => {
    const slots = Array.from({ length: 16 }, (_, at) => ({
      digest: `d${at}`,
      at: 0,
      expiresAt: at === 0 ? 10 : MONTH,
    }));

    expect(hasFreeSlot(schedule({ slots }), 5)).toBe(false);
    expect(hasFreeSlot(schedule({ slots }), 10)).toBe(true);
  });

  it("hold the cooldown from the last run", () => {
    const cooldowns = [{ interfaceKey: "sends", at: 100 }];

    expect(cooldownEnd(schedule({ cooldowns }), "sends", 200)).toBe(700);
    expect(cooldownEnd(schedule({ cooldowns }), "sends", 700)).toBeNull();
    expect(cooldownEnd(schedule({ cooldowns }), "labels", 200)).toBeNull();
  });
});

describe("waitingRows", () => {
  const slots = [
    { digest: "known", at: 1000, expiresAt: 1000 + MONTH },
    { digest: "elsewhere", at: 500, expiresAt: 500 + MONTH },
  ];

  it("joins each live slot with the action that this browser remembers", () => {
    const rows = waitingRows(schedule({ slots }), [remembered("known", 1000)], 1000 + HOUR);

    expect(rows).toEqual([
      {
        kind: "unknown",
        slot: slots[1],
        ready: { kind: "between", first: 500 + HOUR, last: 500 + 24 * HOUR },
      },
      {
        kind: "known",
        slot: slots[0],
        action: remembered("known", 1000),
        readyAt: 1000 + HOUR,
        ready: true,
      },
    ]);
  });

  it("names one ready time for an unknown action when every delay is the same", () => {
    const timings = [{ interfaceKey: "labels", delaySeconds: HOUR, cooldownSeconds: 0 }];
    const elsewhere = { digest: "elsewhere", at: 500, expiresAt: 500 + MONTH };
    const [row] = waitingRows(schedule({ timings, slots: [elsewhere] }), [], 0);

    expect(row).toMatchObject({ kind: "unknown", ready: { kind: "at", readyAt: 500 + HOUR } });
  });

  it("shows a remembered action whose schedule ended, and drops one that ran", () => {
    const ended = remembered("ended", 0);
    const ran = remembered("ran", 1000);
    const now = MONTH + 10;

    expect(waitingRows(schedule(), [ended, ran], now)).toEqual([
      { kind: "expired", action: ended },
    ]);
    expect(stillRemembered(schedule(), [ended, ran], now)).toEqual([ended]);
    expect(stillRemembered(schedule({ slots }), [remembered("known", 1000)], 2000)).toHaveLength(1);
  });
});

it("says how long the bunker waits", () => {
  expect(waitSentence(24 * HOUR)).toBe("This bunker waits 1 day before it runs this action.");
  expect(waitSentence(90)).toBe(
    "This bunker waits 1 minute 30 seconds before it runs this action."
  );
});
