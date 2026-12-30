import { describe, expect, it } from "vitest";

import {
  cooldownEnd,
  type GuardSchedule,
  type ReadAction,
  type ScheduledAction,
  stepWait,
  waitingRows,
  waitSentence,
} from "@/model/guard-schedule";

const HOUR = 3600;
const YEAR = 365 * 24 * HOUR;

const schedule = (overrides: Partial<GuardSchedule> = {}): GuardSchedule => ({
  scope: "scope",
  guarded: true,
  timings: [
    { interfaceKey: "labels", delaySeconds: HOUR, cooldownSeconds: 0, delaySince: 0 },
    { interfaceKey: "sends", delaySeconds: 24 * HOUR, cooldownSeconds: 600, delaySince: 0 },
  ],
  entries: [],
  cooldowns: [],
  ...overrides,
});

const action = (label: string): ScheduledAction => ({
  intent: {
    interface: "solana.org/labels.add@1.2.0",
    implementation: "x@1.0.0",
    inputs: { label },
  },
  interfaceKey: "labels",
});

const read = (...pairs: [string, ReadAction][]) => new Map(pairs);

describe("stepWait", () => {
  const labels = { action: "AAEC", interfaceKey: "labels" };

  it("reads an interface without a timing as undelayed", () => {
    expect(stepWait(schedule(), { action: "AAEC", interfaceKey: "other" }, 0)).toEqual({
      kind: "undelayed",
    });
  });

  it("follows a schedule from its start through its wait, with no end", () => {
    const held = schedule({ entries: [{ action: "AAEC", at: 1000 }] });
    const window = { delaySeconds: HOUR, readyAt: 1000 + HOUR };

    expect(stepWait(schedule(), labels, 1000)).toEqual({ kind: "unscheduled", delaySeconds: HOUR });
    expect(stepWait(held, labels, 1000 + HOUR - 1)).toEqual({ kind: "waiting", ...window });
    expect(stepWait(held, labels, 1000 + HOUR)).toEqual({ kind: "ready", ...window });
    expect(stepWait(held, labels, 1000 + YEAR)).toEqual({ kind: "ready", ...window });
  });

  it("matches only the schedule of the same action", () => {
    const held = schedule({ entries: [{ action: "AAED", at: 1000 }] });

    expect(stepWait(held, labels, 1000 + HOUR).kind).toBe("unscheduled");
  });

  it("names a schedule made before the delay rose as stale", () => {
    const timings = [
      { interfaceKey: "labels", delaySeconds: HOUR, cooldownSeconds: 0, delaySince: 1001 },
    ];
    const held = schedule({ timings, entries: [{ action: "AAEC", at: 1000 }] });

    expect(stepWait(held, labels, 1000 + YEAR)).toEqual({ kind: "stale", delaySeconds: HOUR });
    expect(waitingRows(held, read(["AAEC", action("Alice")]), 1000 + YEAR)).toMatchObject([
      { kind: "known", ready: false, stale: true },
    ]);
  });

  it("names a step that reads an earlier step as one that no schedule can state", () => {
    expect(stepWait(schedule(), { action: null, interfaceKey: "labels" }, 0)).toEqual({
      kind: "unschedulable",
      delaySeconds: HOUR,
    });
  });
});

it("holds the cooldown from the last run", () => {
  const cooldowns = [{ interfaceKey: "sends", at: 100 }];

  expect(cooldownEnd(schedule({ cooldowns }), "sends", 200)).toBe(700);
  expect(cooldownEnd(schedule({ cooldowns }), "sends", 700)).toBeNull();
  expect(cooldownEnd(schedule({ cooldowns }), "labels", 200)).toBeNull();
});

describe("waitingRows", () => {
  const entries = [
    { action: "known", at: 1000 },
    { action: "unreadable", at: 500 },
  ];

  it("joins each schedule with the action that it states, and warns of one it cannot read", () => {
    const actions = read(["known", action("Alice")], ["unreadable", "unreadable"]);
    const rows = waitingRows(schedule({ entries }), actions, 1000 + HOUR);

    expect(rows).toEqual([
      {
        kind: "unreadable",
        entry: entries[1],
        ready: { kind: "between", first: 500 + HOUR, last: 500 + 24 * HOUR },
      },
      {
        kind: "known",
        entry: entries[0],
        action: action("Alice"),
        readyAt: 1000 + HOUR,
        ready: true,
        stale: false,
      },
    ]);
  });

  it("names one ready time for an unreadable action when every delay is the same", () => {
    const timings = [
      { interfaceKey: "labels", delaySeconds: HOUR, cooldownSeconds: 0, delaySince: 0 },
    ];
    const [row] = waitingRows(
      schedule({ timings, entries: [{ action: "x", at: 500 }] }),
      read(["x", "unreadable"]),
      0
    );

    expect(row).toMatchObject({ kind: "unreadable", ready: { kind: "at", readyAt: 500 + HOUR } });
  });

  it("shows no row for an action that the page has not read yet", () => {
    expect(waitingRows(schedule({ entries }), read(), 0)).toEqual([]);
  });
});

it("says how long the bunker waits", () => {
  expect(waitSentence(24 * HOUR)).toBe("This bunker waits 1 day before it runs this action.");
  expect(waitSentence(90)).toBe(
    "This bunker waits 1 minute 30 seconds before it runs this action."
  );
});
