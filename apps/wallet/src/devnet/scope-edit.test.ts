// @vitest-environment jsdom
import { describe, expect, it } from "vitest";

import {
  actionIntents,
  type CurrentScope,
  composedEdits,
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
    scope: { kind: "shared", address: SCOPE },
  },
} as unknown as Session;

const current: CurrentScope = {
  lock: "editable",
  maximumAge: 300,
  follows: null,
  guards: [{ program: "Old" }],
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

  it("keeps one edit for each guard program, the last one", () => {
    const guard = (program: string, config: string): ScopeEdit => ({
      kind: "addGuard",
      guard: { program, config },
    });

    expect(composedEdits([guard("A", "1"), guard("B", "2"), guard("A", "3")])).toEqual([
      guard("B", "2"),
      guard("A", "3"),
    ]);
  });

  it("runs every edit as an intent that the wallet's vault signs for the scope", () => {
    const intents = actionIntents(session, {
      kind: "edit",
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
        guardProgram: "Prog",
        guardConfig: "Conf",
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
      "addGuard",
      "narrow",
      "setLock",
    ]);
  });

  it("removes the marked guards before it adds one, and keeps the other guards", () => {
    const guarded = { ...current, guards: [{ program: "Old" }, { program: "Kept" }] };
    const add = { ...EMPTY_DRAFT, guardProgram: "Prog", guardConfig: "Conf" };

    expect(draftEdits({ ...add, removeGuards: ["Old"] }, guarded).edits).toEqual([
      { kind: "removeGuard", program: "Old" },
      { kind: "addGuard", guard: { program: "Prog", config: "Conf" } },
    ]);
    expect(draftEdits(add, { ...current, guards: [] }).edits).toEqual([
      { kind: "addGuard", guard: { program: "Prog", config: "Conf" } },
    ]);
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

  it("refuses an age that is not a whole number and a guard without both addresses", () => {
    expect(draftEdits({ ...EMPTY_DRAFT, seconds: "1.5" }, current).problem).toContain("seconds");
    expect(draftEdits({ ...EMPTY_DRAFT, guardProgram: "Prog" }, current).problem).toContain(
      "guard"
    );
  });

  it("refuses a guard that the scope has, a fifth guard and a follow without a scope", () => {
    const full = { ...current, guards: ["A", "B", "C", "D"].map((program) => ({ program })) };
    const add = (guardProgram: string) => ({ ...EMPTY_DRAFT, guardProgram, guardConfig: "Conf" });

    expect(draftEdits(add("Old"), current).problem).toContain("already has");
    expect(draftEdits(add("E"), full).problem).toContain("at most 4");
    expect(draftEdits({ ...add("E"), removeGuards: ["A"] }, full).problem).toBeNull();
    expect(draftEdits({ ...EMPTY_DRAFT, follows: "set" }, current).problem).toContain("follow");
  });
});

describe("a move to another scope", () => {
  it("names the owner's key and the scope of the Migrate", () => {
    const [own] = actionIntents(session, { kind: "useOwn" });
    const [join] = actionIntents(session, { kind: "join", scope: "Other" });

    expect(own?.implementation).toBe("chewing.glass/vector.account.migrateOwn@^1");
    expect(own?.inputs.scope).toBeUndefined();
    expect(own?.inputs.key).toBe(OWNER);
    expect(join?.implementation).toBe("chewing.glass/vector.account.migrate@^2");
    expect(join?.inputs.scope).toBe("Other");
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
    expect(
      lockPermits("narrowOnly", { kind: "addGuard", guard: { program: "P", config: "C" } })
    ).toBe(true);
  });
});
