import { hintAt } from "@intents/command/suggest";
import { BOB, testWallet, USDC_MINT } from "@intents/command/test/wallet";
import { describe, expect, it } from "vitest";

import type { CurrentScope } from "@/devnet/scope-edit";
import {
  CATALOG,
  LABELS_ADD,
  NARROW,
  STAKE,
  SWAP,
  TRANSFER,
  TRANSFER_ALL,
  WIDEN,
} from "@/test/catalog";
import type { HeldEntry } from "./send-limits";
import { type StoryWorld, storyChange } from "./story-edits";
import { parsedStory, storyContext } from "./story-parse";
import { storyValues } from "./story-values";

const DEFAULT: CurrentScope = {
  lock: "editable",
  maximumAge: 300,
  loosenDelayHours: 0,
  minimumVersionAgeSeconds: 0n,
  minimumBuilderAgeSlots: 0n,
  follows: null,
  rules: [{ rule: "org:chewing.glass", limits: [] }],
  guards: [],
};

const worldOf = (scope: CurrentScope, entries?: HeldEntry[]): StoryWorld => ({
  scope,
  entries: entries ?? scope.rules.map(({ rule }) => ({ rule, limits: [] })),
  catalog: CATALOG,
  contacts: 1,
  slotTime: { secondsPerSlot: 0.4 },
});

const context = storyContext(testWallet(), storyValues(CATALOG), new Map());

/// The change of the story that `text` states, as the box parses and resolves it.
function changeOf(text: string, world = worldOf(DEFAULT)) {
  const parsed = parsedStory(text, context);
  if (parsed === null) throw new Error(`no story in "${text}"`);

  return storyChange(parsed.story, parsed.values, world);
}

const editsOf = (text: string, world?: StoryWorld) => {
  const change = changeOf(text, world);
  if (change.kind === "refused") throw new Error(change.reason);

  return change.edits;
};

describe("the stories of the scope box", () => {
  it("suggests the stories from the first words", () => {
    const labels = hintAt("only", 4, context).items.map((item) => item.label);

    expect(labels).toEqual(
      expect.arrayContaining(["only send to my contacts", "only allow sends"])
    );
  });

  it("offers the publishers that the registry lists for a blank", () => {
    const text = "allow everything from ";
    const labels = hintAt(text, text.length, context).items.map((item) => item.label);

    expect(labels).toEqual(["chewing.glass", "ore.com"]);
  });

  it("allows a publisher, an action from any provider, and one provider", () => {
    expect(editsOf("allow everything from ore.com")).toEqual([
      { kind: "widen", add: ["org:ore.com"] },
    ]);
    expect(editsOf("allow any provider of stake.delegate")).toEqual([
      { kind: "widen", add: [`interface:${STAKE}@^1`] },
    ]);
    expect(editsOf("allow just stakeProgram.delegate")).toEqual([
      { kind: "widen", add: ["impl:ore.com/stakeProgram.delegate@1.2.0"] },
    ]);
  });

  it("refuses to allow what the scope allows already", () => {
    expect(changeOf("allow everything from chewing.glass")).toMatchObject({ kind: "refused" });
  });

  it("limits the bunker to one publisher", () => {
    const scope = {
      ...DEFAULT,
      rules: [...DEFAULT.rules, { rule: "org:ore.com", limits: [] }],
    };

    expect(editsOf("only allow actions from chewing.glass", worldOf(scope))).toEqual([
      { kind: "narrow", remove: ["org:ore.com"] },
    ]);
  });

  it("refuses to keep only a publisher that cannot change the list again", () => {
    const scope = { ...DEFAULT, rules: [...DEFAULT.rules, { rule: "org:ore.com", limits: [] }] };
    const change = changeOf("only allow actions from ore.com", worldOf(scope));

    expect(change).toMatchObject({ kind: "refused" });
    expect(change.kind === "refused" && change.reason).toContain("ever changing");
  });

  it("keeps only sends, and the actions that change the list", () => {
    expect(editsOf("only allow sends")).toEqual([
      {
        kind: "widen",
        add: [`interface:${TRANSFER}@^1`, `interface:${WIDEN}@^1`, `interface:${NARROW}@^1`],
      },
      { kind: "narrow", remove: ["org:chewing.glass"] },
    ]);
  });

  it("keeps every send to the contacts, and says what it stops", () => {
    const change = changeOf("only send to my contacts");

    expect(change.kind === "ready" && change.edits).toEqual([
      {
        kind: "widen",
        add: [
          `interface:${TRANSFER}@^1 where to in label book`,
          `interface:${TRANSFER_ALL}@^1 where to in label book`,
          `interface:${WIDEN}@^1`,
          `interface:${NARROW}@^1`,
          `interface:${LABELS_ADD}@^1`,
        ],
      },
      { kind: "narrow", remove: ["org:chewing.glass"], replace: [] },
    ]);
    expect(change.kind === "ready" && change.effect.join(" ")).toContain(
      "send only to your 1 contact"
    );
    expect(change.kind === "ready" && change.effect.join(" ")).toContain(
      "everything from chewing.glass"
    );
  });

  it("warns that a bunker without contacts cannot send", () => {
    const change = storyChange("sendToContactsOnly", {}, { ...worldOf(DEFAULT), contacts: 0 });

    expect(change.kind === "ready" && change.effect[0]).toContain("no contacts yet");
  });

  it("tightens a held send entry in place, so the narrow does not remove the new entry", () => {
    const rule = `interface:${TRANSFER}@^1`;
    const scope = {
      ...DEFAULT,
      rules: [
        { rule, limits: [] },
        { rule: `interface:${WIDEN}@^1`, limits: [] },
      ],
    };

    expect(editsOf("only send to my contacts", worldOf(scope))).toEqual([
      { kind: "narrow", remove: [], replace: [`${rule} where to in label book`] },
    ]);
  });

  it("limits each send to one token and an amount, and drops a send that has no amount", () => {
    const change = changeOf("limit each send to 500 usdc");

    expect(change.kind === "ready" && change.edits[0]).toEqual({
      kind: "widen",
      add: [
        `interface:${TRANSFER}@^1 where amount <= 500 and mint == ${USDC_MINT}`,
        `interface:${WIDEN}@^1`,
        `interface:${NARROW}@^1`,
        `interface:${LABELS_ADD}@^1`,
      ],
    });
    expect(change.kind === "ready" && change.effect.join(" ")).toContain("Send all … to …");
  });

  it("keeps the contacts limit when it adds an amount limit", () => {
    const rule = `interface:${TRANSFER}@^1`;
    const scope = {
      ...DEFAULT,
      rules: [
        { rule, limits: [] },
        { rule: `interface:${WIDEN}@^1`, limits: [] },
      ],
    };
    const entries: HeldEntry[] = [
      { rule, limits: [{ name: "to", operator: 5, value: null }] },
      { rule: `interface:${WIDEN}@^1`, limits: [] },
    ];

    expect(editsOf("limit each send to 2.50 usdc", worldOf(scope, entries))).toEqual([
      {
        kind: "narrow",
        remove: [],
        replace: [`${rule} where to in label book and amount <= 2.5 and mint == ${USDC_MINT}`],
      },
    ]);
  });

  it("sets the waits and the lifetime of a signed message", () => {
    expect(editsOf("wait 24 hours before allowing more")).toEqual([
      { kind: "setLoosenDelay", hours: 24 },
    ]);
    expect(editsOf("let signed messages last 10 minutes")).toEqual([
      { kind: "setMaxMessageAge", seconds: 600 },
    ]);
    expect(editsOf("wait 2 days before using new versions")).toEqual([
      {
        kind: "setMinimumVersionAge",
        seconds: 172_800,
        builderSlots: 432_000,
        shown: "2 days (432000 slots for a builder update)",
      },
    ]);
    expect(changeOf("let signed messages last 1 minutes")).toMatchObject({ kind: "refused" });
  });

  it("locks, hands over and follows", () => {
    expect(editsOf("freeze this bunker")).toEqual([{ kind: "setLock", lock: "frozen" }]);
    expect(editsOf("only allow less from now on")).toEqual([
      { kind: "setLock", lock: "narrowOnly" },
    ]);
    expect(editsOf("give control to bob")).toEqual([{ kind: "setAuthority", authority: BOB }]);
    expect(editsOf(`follow shared list ${BOB}`)).toEqual([{ kind: "follow", follows: BOB }]);
    expect(changeOf("stop following")).toMatchObject({ kind: "refused" });
    expect(editsOf("stop following", worldOf({ ...DEFAULT, follows: BOB }))).toEqual([
      { kind: "follow", follows: null },
    ]);
  });

  it("refuses what the lock forbids", () => {
    const locked = worldOf({ ...DEFAULT, lock: "narrowOnly" });

    expect(changeOf("allow everything from ore.com", locked)).toMatchObject({ kind: "refused" });
    expect(changeOf("only allow less from now on", locked)).toMatchObject({ kind: "refused" });
    expect(editsOf("freeze this bunker", locked)).toEqual([{ kind: "setLock", lock: "frozen" }]);
  });

  it("needs two steps for a send limit under a wait", () => {
    const change = changeOf(
      "only send to my contacts",
      worldOf({ ...DEFAULT, loosenDelayHours: 24 })
    );

    expect(change.kind === "refused" && change.reason).toContain("two steps");
    expect(SWAP).toBe("chewing.glass/token.swap");
  });
});
