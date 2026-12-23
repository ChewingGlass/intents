// @vitest-environment jsdom
import { describe, expect, it } from "vitest";

import {
  actionIntents,
  type CurrentScope,
  composedEdits,
  delayedEdit,
  draftEdits,
  EMPTY_DRAFT,
  lockPermits,
  type ScopeEdit,
} from "./scope-edit";
import type { Session } from "./session";

const VAULT = "Vau1t11111111111111111111111111111111111111";
const SCOPE = "5copeAddress11111111111111111111111111111111";
const OWNER = "0wner111111111111111111111111111111111111111";

const session = {
  owner: { address: OWNER },
  wallet: {
    address: "Vector1111111111111111111111111111111111111",
    vault: VAULT,
    index: 3,
    scope: { kind: "own", address: SCOPE },
  },
} as unknown as Session;

const current: CurrentScope = {
  lock: "editable",
  maximumAge: 300,
  follows: null,
  loosenDelayHours: 0,
  guards: [{ program: "Old" }],
  rules: [
    { rule: "org:old", limits: [] },
    { rule: "org:chewing.glass", limits: [] },
  ],
};

describe("a flow of scope edits", () => {
  it("joins the entries of like edits and orders the flow so the authority changes last", () => {
    const edits: ScopeEdit[] = [
      { kind: "setAuthority", authority: OWNER },
      { kind: "narrow", remove: ["org:a"] },
      { kind: "setLock", lock: "frozen" },
      { kind: "widen", add: ["org:b"] },
      { kind: "narrow", remove: ["org:c"] },
      { kind: "widen", add: ["org:d"] },
    ];

    expect(composedEdits(edits)).toEqual([
      { kind: "widen", add: ["org:b", "org:d"] },
      { kind: "narrow", remove: ["org:a", "org:c"] },
      { kind: "setLock", lock: "frozen" },
      { kind: "setAuthority", authority: OWNER },
    ]);
  });

  it("keeps the removal of each guard", () => {
    const removals: ScopeEdit[] = ["A", "B"].map((program) => ({ kind: "removeGuard", program }));

    expect(composedEdits(removals)).toEqual(removals);
  });

  it("runs every edit as an intent that the wallet's vault signs for the scope", () => {
    const intents = actionIntents(session, {
      edits: [
        { kind: "widen", add: ["org:ore.com"] },
        { kind: "removeGuard", program: "Prog" },
      ],
    });

    expect(intents.map(({ interface: name }) => name)).toEqual([
      "chewing.glass/scope.widen@^1",
      "chewing.glass/scope.removeGuard@^1",
    ]);
    expect(
      intents.every(({ inputs }) => inputs.authority === VAULT && inputs.scope === SCOPE)
    ).toBe(true);
  });
});

describe("a form of scope edits", () => {
  it("states no edit for an untouched form and keeps unchanged values out", () => {
    expect(draftEdits(EMPTY_DRAFT, current)).toEqual({ edits: [], problem: null });
    expect(draftEdits({ ...EMPTY_DRAFT, lock: "editable", seconds: "300" }, current).edits).toEqual(
      []
    );
  });

  it("states one edit for each changed field", () => {
    const { edits } = draftEdits(
      {
        ...EMPTY_DRAFT,
        add: "org:ore.com, org:x",
        remove: ["org:old"],
        lock: "narrowOnly",
        seconds: "120",
        removeGuards: ["Old"],
        follows: "set",
        followedScope: "Followed",
      },
      current
    );

    expect(edits.map(({ kind }) => kind)).toEqual([
      "widen",
      "setMaxMessageAge",
      "follow",
      "removeGuard",
      "narrow",
      "setLock",
    ]);
  });

  it("removes the marked guards that the scope holds", () => {
    const guarded = { ...current, guards: [{ program: "Old" }, { program: "Kept" }] };

    expect(draftEdits({ ...EMPTY_DRAFT, removeGuards: ["Old", "Gone"] }, guarded).edits).toEqual([
      { kind: "removeGuard", program: "Old" },
    ]);
  });

  it("follows a scope, stops following it, and states no edit for the same scope", () => {
    const following = { ...current, follows: "Followed" };
    const follow = (followedScope: string) => ({
      ...EMPTY_DRAFT,
      follows: "set" as const,
      followedScope,
    });

    expect(draftEdits(follow("Followed"), current).edits).toEqual([
      { kind: "follow", follows: "Followed" },
    ]);
    expect(draftEdits(follow("Followed"), following).edits).toEqual([]);
    expect(draftEdits({ ...EMPTY_DRAFT, follows: "stop" }, following).edits).toEqual([
      { kind: "follow", follows: null },
    ]);
    expect(draftEdits({ ...EMPTY_DRAFT, follows: "stop" }, current).edits).toEqual([]);
  });

  it.each(["1.5", "119", "2592001", "99999999"])("refuses the maximum age %s", (seconds) => {
    expect(draftEdits({ ...EMPTY_DRAFT, seconds }, current).problem).toContain("seconds");
  });

  it("refuses text that is not a rule and a follow without a scope", () => {
    expect(draftEdits({ ...EMPTY_DRAFT, add: "ore.com" }, current).problem).toContain("ore.com");
    expect(draftEdits({ ...EMPTY_DRAFT, follows: "set" }, current).problem).toContain("follow");
  });

  it("refuses a removal that locks the bunker out", () => {
    const { edits, problem } = draftEdits(
      { ...EMPTY_DRAFT, remove: ["org:chewing.glass"] },
      current
    );

    expect(edits).toEqual([]);
    expect(problem).toContain("for ever");
  });

  it("refuses what the lock forbids", () => {
    const locked = { ...current, lock: "narrowOnly" as const };

    expect(draftEdits({ ...EMPTY_DRAFT, add: "org:x" }, locked).problem).toContain("lock");
    expect(draftEdits({ ...EMPTY_DRAFT, seconds: "600" }, locked).problem).toContain("lock");
    expect(draftEdits({ ...EMPTY_DRAFT, seconds: "120" }, locked).problem).toBeNull();
  });

  it("states one delayed change at a time when the scope has a delay", () => {
    const delayed = { ...current, loosenDelayHours: 24 };
    const add = { ...EMPTY_DRAFT, add: "org:x" };

    expect(draftEdits({ ...add, seconds: "600" }, delayed).problem).toContain("one by one");
    expect(draftEdits({ ...add, seconds: "120" }, delayed).problem).toBeNull();
    expect(draftEdits({ ...add, seconds: "600" }, current).problem).toBeNull();
  });
});

describe("the delay of a scope", () => {
  it("holds back what lets the bunker do more", () => {
    const delayed = { maximumAge: 300, loosenDelayHours: 1 };
    const widen: ScopeEdit = { kind: "widen", add: ["org:x"] };

    expect(delayedEdit(widen, delayed)).toEqual(widen);
    expect(delayedEdit(widen, { ...delayed, loosenDelayHours: 0 })).toBeNull();
    expect(delayedEdit({ kind: "setMaxMessageAge", seconds: 200 }, delayed)).toBeNull();
    expect(delayedEdit({ kind: "setMaxMessageAge", seconds: 400 }, delayed)).not.toBeNull();
    expect(delayedEdit({ kind: "narrow", remove: ["org:x"] }, delayed)).toBeNull();
  });
});

describe("a lock", () => {
  it("permits what the registry permits", () => {
    const widen: ScopeEdit = { kind: "widen", add: [] };
    const authority: ScopeEdit = { kind: "setAuthority", authority: OWNER };

    expect(lockPermits("editable", widen)).toBe(true);
    expect(lockPermits("narrowOnly", widen)).toBe(false);
    expect(lockPermits("frozen", widen)).toBe(false);
    expect(lockPermits("frozen", authority)).toBe(true);
    expect(lockPermits("narrowOnly", { kind: "follow", follows: "Other" })).toBe(false);
    expect(lockPermits("frozen", { kind: "cancelChange" })).toBe(true);
  });
});
