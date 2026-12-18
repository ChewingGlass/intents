// @vitest-environment jsdom
import { describe, expect, it } from "vitest";

import {
  actionIntents,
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

const current = { lock: "editable" as const, maximumAge: 300, guard: { program: "Old" } };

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
        guard: "set",
        guardProgram: "Prog",
        guardConfig: "Conf",
      },
      current
    );

    expect(edits.map(({ kind }) => kind)).toEqual([
      "widen",
      "setMaxMessageAge",
      "removeGuard",
      "addGuard",
      "narrow",
      "setLock",
    ]);
  });

  it("removes the current guard before it adds a new one, and adds only to an unguarded scope", () => {
    const set = {
      ...EMPTY_DRAFT,
      guard: "set" as const,
      guardProgram: "Prog",
      guardConfig: "Conf",
    };

    expect(draftEdits(set, current).edits).toEqual([
      { kind: "removeGuard", program: "Old" },
      { kind: "addGuard", guard: { program: "Prog", config: "Conf" } },
    ]);
    expect(draftEdits(set, { ...current, guard: null }).edits).toEqual([
      { kind: "addGuard", guard: { program: "Prog", config: "Conf" } },
    ]);
    expect(draftEdits({ ...EMPTY_DRAFT, guard: "clear" }, current).edits).toEqual([
      { kind: "removeGuard", program: "Old" },
    ]);
  });

  it("refuses an age that is not a whole number and a guard without both addresses", () => {
    expect(draftEdits({ ...EMPTY_DRAFT, seconds: "1.5" }, current).problem).toContain("seconds");
    expect(
      draftEdits({ ...EMPTY_DRAFT, guard: "set", guardProgram: "Prog" }, current).problem
    ).toContain("guard");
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
  });
});
