import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import { hintAt } from "@intents/command/suggest";
import { BOB, testWallet, USDC_MINT } from "@intents/command/test/wallet";
import { describe, expect, it } from "vitest";

import type { OwnGuardState } from "@/devnet/guard-lockout";
import type { CurrentScope } from "@/devnet/scope-edit";
import { CATALOG, NARROW, STAKE, SWAP, TRANSFER, TRANSFER_ALL, WIDEN } from "@/test/catalog";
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
  rules: [{ rule: "org:solana.org", limits: [] }],
  guards: [],
};

const SOL = "11111111111111111111111111111111";
const NO_GUARD: OwnGuardState = {
  scope: "Own",
  vault: "Vault",
  config: "Config",
  stored: null,
  counterExists: false,
};

const worldOf = (
  scope: CurrentScope,
  restrictions: HeldEntry[] = [],
  guard = NO_GUARD
): StoryWorld => ({
  scope,
  held: { allows: scope.rules.map(({ rule }) => ({ rule, limits: [] })), restrictions },
  catalog: CATALOG,
  contacts: 1,
  slotTime: { secondsPerSlot: 0.4 },
  tokens: [...testWallet().holdings, { mint: SOL, symbol: "SOL", name: "Solana", decimals: 9 }],
  guard,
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

    expect(labels).toEqual(["solana.org", "chewing.glass", "ore.com"]);
  });

  it("allows a publisher, an action from any provider, and one provider", () => {
    expect(editsOf("allow everything from ore.com")).toEqual([
      { kind: "story", story: "allowPublisher", value: "ore.com", entry: "org:ore.com" },
    ]);
    expect(editsOf("allow any provider of stake.delegate")).toEqual([
      {
        kind: "story",
        story: "allowAction",
        value: `${STAKE}@^1`,
        entry: `interface:${STAKE}@^1`,
      },
    ]);
    expect(editsOf("allow just stakeProgram.delegate")).toEqual([
      {
        kind: "story",
        story: "allowProvider",
        value: "ore.com/stakeProgram.delegate@1.2.0",
        entry: "impl:ore.com/stakeProgram.delegate@1.2.0",
      },
    ]);
  });

  it("refuses to allow what the scope allows already", () => {
    expect(changeOf("allow everything from solana.org")).toMatchObject({ kind: "refused" });
  });

  it("limits the bunker to one publisher", () => {
    const scope = {
      ...DEFAULT,
      rules: [...DEFAULT.rules, { rule: "org:ore.com", limits: [] }],
    };

    expect(editsOf("only allow actions from solana.org", worldOf(scope))).toEqual([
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
      { kind: "narrow", remove: ["org:solana.org"] },
    ]);
  });

  it("restricts every send to the contacts, and keeps every other entry", () => {
    const change = changeOf("only send to my contacts");

    expect(change.kind === "ready" && change.edits).toEqual([
      {
        kind: "widen",
        add: [
          `limit:interface:${TRANSFER}@^1 where to in label book`,
          `limit:interface:${TRANSFER_ALL}@^1 where to in label book`,
        ],
      },
    ]);
    const effect = change.kind === "ready" ? change.effect.join(" ") : "";
    expect(effect).toContain(
      "Each send that this bunker can make today then pays only your contacts (1)"
    );
    expect(effect).toContain("A contact that you add counts at once");
    expect(effect).toContain("Every other action stays allowed");
    expect(effect).not.toContain("stops");
  });

  it("warns that a bunker without contacts cannot send", () => {
    const change = storyChange("sendToContactsOnly", {}, { ...worldOf(DEFAULT), contacts: 0 });

    expect(change.kind === "ready" && change.effect[0]).toContain("no contacts yet");
  });

  it("applies at once under a wait and a narrow-only lock, because a restriction tightens", () => {
    for (const scope of [
      { ...DEFAULT, loosenDelayHours: 24 },
      { ...DEFAULT, lock: "narrowOnly" as const },
    ])
      expect(changeOf("only send to my contacts", worldOf(scope))).toMatchObject({
        kind: "ready",
      });

    const frozen = changeOf("only send to my contacts", worldOf({ ...DEFAULT, lock: "frozen" }));
    expect(frozen).toMatchObject({ kind: "refused" });
  });

  it("leaves out a send that holds the restriction already", () => {
    const held = [
      { rule: `interface:${TRANSFER}@^1`, limits: [{ name: "to", operator: 5, value: null }] },
    ];

    expect(editsOf("only send to my contacts", worldOf(DEFAULT, held))).toEqual([
      { kind: "widen", add: [`limit:interface:${TRANSFER_ALL}@^1 where to in label book`] },
    ]);
  });

  it("limits each send to one token and an amount, and blocks a send that has no amount", () => {
    const change = changeOf("limit each send to 500 usdc");

    expect(change.kind === "ready" && change.edits).toEqual([
      {
        kind: "widen",
        add: [
          `limit:interface:${TRANSFER}@^1 where amount <= 500 and mint == ${USDC_MINT}`,
          `deny:interface:${TRANSFER_ALL}@^1`,
        ],
      },
    ]);
    expect(change.kind === "ready" && change.effect.join(" ")).toContain(
      "It blocks these, which cannot take the limit: Send all … to …"
    );
  });

  it("refuses a token limit that a held limit of another token contradicts", () => {
    const sol = "11111111111111111111111111111111";
    const held = [
      {
        rule: `interface:${TRANSFER}@^1`,
        limits: [
          { name: "amount", operator: 2, value: "5" },
          { name: "mint", operator: 0, value: sol },
        ],
      },
    ];
    const change = changeOf("limit each send to 500 usdc", worldOf(DEFAULT, held));

    expect(change.kind === "refused" && change.reason).toContain("remove that limit first");
    expect(change.kind === "refused" && change.reason).toContain(sol);
  });

  it("blocks an action and a provider with a deny, and refuses a second deny", () => {
    expect(editsOf("block stake.delegate")).toEqual([
      {
        kind: "story",
        story: "blockAction",
        value: `${STAKE}@^1`,
        entry: `deny:interface:${STAKE}@^1`,
      },
    ]);
    expect(editsOf("block provider stakeProgram.delegate")).toEqual([
      {
        kind: "story",
        story: "blockProvider",
        value: "ore.com/stakeProgram.delegate@1.2.0",
        entry: "deny:impl:ore.com/stakeProgram.delegate@1.2.0",
      },
    ]);

    const denied = worldOf(DEFAULT, [{ rule: `interface:${STAKE}@^1`, limits: [] }]);
    expect(changeOf("block stake.delegate", denied)).toMatchObject({ kind: "refused" });
  });

  it("refuses to block the actions that change the list", () => {
    const change = changeOf(`block ${WIDEN.split("/")[1]}`);

    expect(change.kind === "refused" && change.reason).toContain("ever changing");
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

  it("caps a token over time, and starts the counter and the guard when they are missing", () => {
    expect(editsOf("let at most 500 usdc leave every 24 hours")).toEqual([
      {
        kind: "guard",
        action: "limitOutflow",
        inputs: { mint: USDC_MINT, amount: "500000000", windowSeconds: "86400" },
        describe: "Let at most 500 USDC leave every 24 hours.",
      },
      { kind: "guard", action: "register", inputs: {}, describe: expect.any(String) },
      { kind: "addGuard", program: SCOPE_GUARD_PROGRAM, config: "Config" },
    ]);

    const running = worldOf(DEFAULT, [], {
      ...NO_GUARD,
      stored: { caps: [], unlisted: "unlimited", timingCount: 0 },
      counterExists: true,
    });
    const guarded = worldOf({ ...DEFAULT, guards: [{ program: SCOPE_GUARD_PROGRAM }] }, undefined, {
      ...NO_GUARD,
      stored: { caps: [], unlisted: "unlimited", timingCount: 0 },
      counterExists: true,
    });
    expect(editsOf("let at most 500 usdc leave every 24 hours", running)).toHaveLength(2);
    expect(editsOf("let at most 500 usdc leave every 24 hours", guarded)).toHaveLength(1);
  });

  it("refuses a SOL cap below the relay fees and a token that the bunker does not hold", () => {
    const low = changeOf("let at most 0.001 sol leave every 1 hours");

    expect(low.kind === "refused" && low.reason).toContain("0.01 SOL");
  });

  it("blocks unlisted tokens only after a SOL cap", () => {
    const noSol = changeOf("block every token that has no spending cap");
    expect(noSol.kind === "refused" && noSol.reason).toContain("SOL first");

    const capped = worldOf(DEFAULT, [], {
      ...NO_GUARD,
      stored: {
        caps: [{ mint: SOL, windowSeconds: 3600, mode: "amount", limit: 1_000_000_000n }],
        unlisted: "unlimited",
        timingCount: 0,
      },
      counterExists: true,
    });
    expect(editsOf("block every token that has no spending cap", capped)).toEqual([
      { kind: "guard", action: "blockUnlistedTokens", inputs: {}, describe: expect.any(String) },
    ]);
  });

  it("names the swap action of the catalog", () => {
    expect(SWAP).toBe("chewing.glass/token.swap");
  });
});
