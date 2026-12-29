// @vitest-environment jsdom
import { describe, expect, it } from "vitest";

import {
  actionIntents,
  type CurrentScope,
  composedEdits,
  delayedEdit,
  describeEdit,
  draftEdits,
  EMPTY_DRAFT,
  editsProblem,
  editWarning,
  intentOf,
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
  minimumVersionAgeSeconds: 0n,
  minimumBuilderAgeSlots: 0n,
  follows: null,
  loosenDelayHours: 0,
  guards: [{ program: "Old" }],
  rules: [
    { rule: "org:old", limits: [] },
    { rule: "org:solana.org", limits: [] },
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
      "solana.org/scope.widen@^1",
      "solana.org/scope.removeGuard@^1",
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
        follow: { kind: "set", scope: "Followed" },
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
    const follow = (scope: string) => ({
      ...EMPTY_DRAFT,
      follow: { kind: "set" as const, scope },
    });

    expect(draftEdits(follow("Followed"), current).edits).toEqual([
      { kind: "follow", follows: "Followed" },
    ]);
    expect(draftEdits(follow("Followed"), following).edits).toEqual([]);
    expect(draftEdits({ ...EMPTY_DRAFT, follow: { kind: "stop" } }, following).edits).toEqual([
      { kind: "follow", follows: null },
    ]);
    expect(draftEdits({ ...EMPTY_DRAFT, follow: { kind: "stop" } }, current).edits).toEqual([]);
  });

  it.each(["1.5", "119", "2592001", "99999999"])("refuses the maximum age %s", (seconds) => {
    expect(draftEdits({ ...EMPTY_DRAFT, seconds }, current).problem).toContain("seconds");
  });

  it("refuses text that is not a rule and a follow without a scope", () => {
    expect(draftEdits({ ...EMPTY_DRAFT, add: "ore.com" }, current).problem).toContain("ore.com");
    expect(
      draftEdits({ ...EMPTY_DRAFT, follow: { kind: "set", scope: "" } }, current).problem
    ).toContain("follow");
  });

  it("drafts a removal of the last rule that changes the scope, which the signed text's check classifies", () => {
    const { edits, problem } = draftEdits({ ...EMPTY_DRAFT, remove: ["org:solana.org"] }, current);

    expect(edits).toEqual([{ kind: "narrow", remove: ["org:solana.org"] }]);
    expect(problem).toBeNull();
  });

  it("refuses what the lock forbids", () => {
    const locked = { ...current, lock: "narrowOnly" as const };

    expect(draftEdits({ ...EMPTY_DRAFT, add: "org:x" }, locked).problem).toContain(
      "only allow less"
    );
    expect(draftEdits({ ...EMPTY_DRAFT, seconds: "600" }, locked).problem).toContain(
      "only allow less"
    );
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
    const delayed = {
      maximumAge: 300,
      minimumVersionAgeSeconds: 200n,
      minimumBuilderAgeSlots: 1000n,
      loosenDelayHours: 1,
    };
    const widen: ScopeEdit = { kind: "widen", add: ["org:x"] };

    expect(delayedEdit(widen, delayed)).toEqual(widen);
    expect(delayedEdit(widen, { ...delayed, loosenDelayHours: 0 })).toBeNull();
    expect(delayedEdit({ kind: "setMaxMessageAge", seconds: 200 }, delayed)).toBeNull();
    expect(delayedEdit({ kind: "setMaxMessageAge", seconds: 400 }, delayed)).not.toBeNull();
    expect(delayedEdit({ kind: "narrow", remove: ["org:x"] }, delayed)).toBeNull();
  });

  it("runs a tightening apart from a loosening, so the tightening applies at once", () => {
    const edits: ScopeEdit[] = [
      { kind: "widen", add: ["deny:org:x", "org:y"] },
      { kind: "narrow", remove: ["org:z", "deny:org:w"] },
    ];

    expect(composedEdits(edits)).toEqual([
      { kind: "widen", add: ["deny:org:x"] },
      { kind: "widen", add: ["org:y"] },
      { kind: "narrow", remove: ["org:z"] },
      { kind: "narrow", remove: ["deny:org:w"] },
    ]);

    const delayed = {
      maximumAge: 300,
      minimumVersionAgeSeconds: 0n,
      minimumBuilderAgeSlots: 0n,
      loosenDelayHours: 1,
    };
    expect(delayedEdit({ kind: "widen", add: ["deny:org:x", "org:y"] }, delayed)).toEqual({
      kind: "widen",
      add: ["org:y"],
    });
    expect(delayedEdit({ kind: "narrow", remove: ["org:z", "deny:org:w"] }, delayed)).toEqual({
      kind: "narrow",
      remove: ["deny:org:w"],
    });
  });

  it("holds back a removed restriction, and lets an added one through at once", () => {
    const delayed = {
      maximumAge: 300,
      minimumVersionAgeSeconds: 0n,
      minimumBuilderAgeSlots: 0n,
      loosenDelayHours: 1,
    };
    const removal: ScopeEdit = { kind: "narrow", remove: ["deny:org:x"] };
    const story: ScopeEdit = {
      kind: "story",
      story: "blockAction",
      value: "a.b/c@^1",
      entry: "deny:interface:a.b/c@^1",
    };

    expect(delayedEdit(removal, delayed)).toEqual(removal);
    expect(
      delayedEdit({ kind: "widen", add: ["limit:org:x where to in label book"] }, delayed)
    ).toBeNull();
    expect(delayedEdit({ kind: "widen", add: ["deny:org:x", "org:y"] }, delayed)).not.toBeNull();
    expect(delayedEdit(story, delayed)).toBeNull();
  });
});

describe("a lock", () => {
  it("permits what the registry permits", () => {
    expect(lockPermits("editable", "widen")).toBe(true);
    expect(lockPermits("narrowOnly", "widen")).toBe(true);
    expect(lockPermits("frozen", "widen")).toBe(false);
    expect(lockPermits("frozen", "setAuthority")).toBe(true);
    expect(lockPermits("narrowOnly", "follow")).toBe(false);
    expect(lockPermits("narrowOnly", "narrow")).toBe(true);
    expect(lockPermits("frozen", "setLock")).toBe(false);
    expect(lockPermits("frozen", "cancelChange")).toBe(true);
  });

  it("lets a narrow-only scope take a restriction, and refuses an allow rule or a removed restriction", () => {
    const narrowOnly: CurrentScope = { ...current, lock: "narrowOnly" };

    expect(editsProblem([{ kind: "widen", add: ["deny:org:x"] }], narrowOnly)).toBeNull();
    expect(editsProblem([{ kind: "widen", add: ["org:x"] }], narrowOnly)).toContain(
      "only allow less"
    );
    expect(editsProblem([{ kind: "narrow", remove: ["deny:org:x"] }], narrowOnly)).toContain(
      "only allow less"
    );
    expect(
      editsProblem([{ kind: "widen", add: ["deny:org:x"] }], { ...current, lock: "frozen" })
    ).toContain("frozen");
  });

  it("drafts a restriction of the actions that change the scope, which the signed text's check classifies", () => {
    for (const entry of [
      "deny:org:solana.org",
      "limit:interface:solana.org/scope.narrow@^1 where scope == x",
      "deny:org:ore.com",
    ])
      expect(editsProblem([{ kind: "widen", add: [entry] }], current)).toBeNull();
  });
});

describe("each kind of edit", () => {
  const rows: { edit: ScopeEdit; inputs: object; text: string; warns: boolean }[] = [
    {
      edit: { kind: "cancelChange" },
      inputs: {},
      text: "Cancel the change that waits for the delay.",
      warns: false,
    },
    {
      edit: { kind: "widen", add: ["org:a", "org:b"] },
      inputs: { entries: ["org:a", "org:b"] },
      text: "Add org:a, org:b.",
      warns: false,
    },
    {
      edit: { kind: "setMaxMessageAge", seconds: 400 },
      inputs: { seconds: "400" },
      text: "Let a signed message stay valid for at most 400 seconds.",
      warns: false,
    },
    {
      edit: { kind: "follow", follows: "Other" },
      inputs: { follows: "Other" },
      text: "Follow the scope Other.",
      warns: true,
    },
    {
      edit: { kind: "follow", follows: null },
      inputs: {},
      text: "Stop following another scope.",
      warns: false,
    },
    {
      edit: { kind: "removeGuard", program: "Old" },
      inputs: { program: "Old" },
      text: "Remove the guard Old.",
      warns: false,
    },
    {
      edit: { kind: "narrow", remove: ["org:a"] },
      inputs: { remove: ["org:a"] },
      text: "Remove org:a.",
      warns: false,
    },
    {
      edit: { kind: "setLock", lock: "frozen" },
      inputs: { lock: "frozen" },
      text: "Freeze this bunker's scope.",
      warns: true,
    },
    {
      edit: { kind: "setAuthority", authority: OWNER },
      inputs: { newAuthority: OWNER },
      text: `Give control of the scope to ${OWNER}.`,
      warns: true,
    },
  ];

  it.each(rows)(
    "runs, says and warns as its row states: $text",
    ({ edit, inputs, text, warns }) => {
      const intent = intentOf(session, SCOPE, edit);

      expect(intent.interface).toBe(`solana.org/scope.${edit.kind}@^1`);
      expect(intent.implementation).toBe(`solana.org/intents.scope.${edit.kind}@^1`);
      expect(intent.inputs).toEqual({ scope: SCOPE, authority: VAULT, ...inputs });
      expect(describeEdit(edit)).toBe(text);
      expect(editWarning(edit) !== null).toBe(warns);
    }
  );
});

describe("the minimum version age and known recipients of a draft", () => {
  const slotTime = { secondsPerSlot: 0.2 };
  const day = { ...current, minimumVersionAgeSeconds: 86_400n, minimumBuilderAgeSlots: 432_000n };
  const age = (days: string, hours = "") => ({ ...EMPTY_DRAFT, minimumAge: { days, hours } });

  it("stores the seconds, and the builder slots at the measured slot time", () => {
    expect(draftEdits(age("2"), day, slotTime).edits).toEqual([
      {
        kind: "setMinimumVersionAge",
        seconds: 172_800,
        builderSlots: 864_000,
        shown: "2 days (864000 slots for a builder update)",
      },
    ]);
    expect(draftEdits(age("1"), day, slotTime).edits).toEqual([]);
    expect(draftEdits(age("1"), day).problem).toMatch(/slot time/);
    expect(draftEdits(age("one"), day, slotTime).problem).toMatch(/whole number/);
  });

  it("holds the same age for the delay when the slot time gives fewer builder slots", () => {
    const fewer = draftEdits(age("1"), day, { secondsPerSlot: 0.4 }).edits[0];
    if (fewer === undefined) throw new Error("no edit");

    expect(fewer).toMatchObject({ seconds: 86_400, builderSlots: 216_000 });
    expect(delayedEdit(fewer, { ...day, loosenDelayHours: 1 })).toEqual(fewer);
  });

  it("holds a shorter minimum for the delay, and a narrow-only lock refuses it", () => {
    const shorter = draftEdits(age("0", "6"), day, slotTime).edits[0];
    if (shorter === undefined) throw new Error("no edit");

    expect(delayedEdit(shorter, { ...day, loosenDelayHours: 1 })).toEqual(shorter);
    expect(
      delayedEdit(draftEdits(age("3"), day, slotTime).edits[0] ?? shorter, {
        ...day,
        loosenDelayHours: 1,
      })
    ).toBeNull();
    expect(draftEdits(age("0", "6"), { ...day, lock: "narrowOnly" }, slotTime).problem).toMatch(
      /refuses/
    );
  });

  it("limits each added rule's input to the label book", () => {
    const known = {
      ...EMPTY_DRAFT,
      add: "interface:solana.org/token.transfer@^1",
      knownRecipients: "to",
    };

    expect(draftEdits(known, current).edits).toEqual([
      { kind: "widen", add: ["interface:solana.org/token.transfer@^1 where to in label book"] },
    ]);
    expect(draftEdits({ ...known, add: "org:ore.com" }, current).problem).toMatch(/org: rule/);
    expect(draftEdits({ ...known, knownRecipients: "" }, current).problem).toMatch(
      /Name the address input/
    );
  });
});

describe("the loosening delay and a narrowing that tightens limits", () => {
  it("sets a longer delay at once and holds a shorter one for the delay", () => {
    const day = { ...current, loosenDelayHours: 24 };

    expect(delayedEdit({ kind: "setLoosenDelay", hours: 48 }, day)).toBeNull();
    expect(delayedEdit({ kind: "setLoosenDelay", hours: 1 }, day)).toEqual({
      kind: "setLoosenDelay",
      hours: 1,
    });
    expect(intentOf(session, SCOPE, { kind: "setLoosenDelay", hours: 24 })).toMatchObject({
      interface: "solana.org/scope.setLoosenDelay@^1",
      inputs: { hours: "24" },
    });
  });

  it("sends the replaced entries only when a narrowing has them", () => {
    const entry = "interface:solana.org/token.transfer@^1 where to in label book";

    expect(intentOf(session, SCOPE, { kind: "narrow", remove: ["org:x"] }).inputs).toEqual({
      scope: SCOPE,
      authority: VAULT,
      remove: ["org:x"],
    });
    expect(
      composedEdits([
        { kind: "narrow", remove: ["org:x"] },
        { kind: "narrow", remove: [], replace: [entry] },
      ])
    ).toEqual([{ kind: "narrow", remove: ["org:x"], replace: [entry] }]);
  });
});
