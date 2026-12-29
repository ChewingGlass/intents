// The adapter from a filled story to the edits that it signs. A story that one published action
// states runs that action, such as `solana.org/scope.story.allowPublisher`. A story that changes
// several entries runs the scope's primitive edits. Every edit goes through the checks of the rest
// of the page: the lock, the one waiting change, and the lockout.

import { fromBase58 } from "@intents/client/encoding";
import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import type { TokenInfo } from "@intents/command/model/holdings";
import { MIN_OWN_SOL_CAP_LAMPORTS, type OwnGuardState } from "@/devnet/guard-lockout";
import {
  type CurrentScope,
  editsProblem,
  entriesAdded,
  type GuardEdit,
  type ScopeEdit,
  type StoryEdit,
} from "@/devnet/scope-edit";
import { durationText, type SlotTime, secondsOf, slotsOf } from "@/devnet/version-age";
import type { Catalog } from "@/model/publisher-catalog";
import { parseRule, restrictionText, ruleOfEntry } from "@/model/scope-rule";
import {
  amountLimit,
  contactsLimit,
  type HeldScope,
  limitSends,
  type SendChange,
} from "@/model/send-limits";
import type { StoryId } from "@/model/story-definitions";
import { SOL_MINT } from "@/tokens";

export interface StoryWorld {
  scope: CurrentScope;
  held: HeldScope;
  catalog: Catalog;
  contacts: number;
  slotTime: SlotTime | undefined;
  /// The tokens that the bunker holds, for the decimals of a spending cap.
  tokens: readonly TokenInfo[];
  /// The scope guard of the bunker's own scope, or `undefined` while the page reads it.
  guard: OwnGuardState | undefined;
}

/// The values of a story's blanks, each one resolved: a rule for a publisher, an action or a
/// provider, an address for a token or a key, and the typed text for a number.
export type StoryValues = Readonly<Record<string, string>>;

export type StoryChange =
  | { kind: "ready"; edits: ScopeEdit[]; effect: string[] }
  | { kind: "refused"; reason: string };

const refused = (reason: string): StoryChange => ({ kind: "refused", reason });

const MAX_U16 = 65_535;
const SECONDS_PER_MINUTE = 60;
const SHORTEST_MINUTES = 2;
const LONGEST_MINUTES = 43_200;

function wholeIn(text: string | undefined, low: number, high: number): number | null {
  if (text === undefined || !/^\d{1,6}$/.test(text)) return null;

  const value = Number(text);

  return value >= low && value <= high ? value : null;
}

function isAddress(text: string | undefined): text is string {
  try {
    return text !== undefined && fromBase58(text).length === 32;
  } catch {
    return false;
  }
}

function ruleValue(text: string | undefined, kind: "org" | "interface" | "impl"): string | null {
  const parsed = text === undefined ? null : parseRule(text);

  return parsed?.kind === kind && text !== undefined ? text : null;
}

const heldRules = (world: StoryWorld) => world.scope.rules.map(({ rule }) => rule);

/// The published story action that adds `rule`, whose value is the rule without its prefix.
function allowRule(
  story: StoryEdit["story"],
  rule: string | null,
  world: StoryWorld,
  effect: string
): StoryChange {
  if (rule === null) return refused("Pick one from the list.");
  if (heldRules(world).includes(rule)) return refused("This bunker allows it already.");

  const value = rule.slice(rule.indexOf(":") + 1);

  return { kind: "ready", edits: [{ kind: "story", story, value, entry: rule }], effect: [effect] };
}

/// The published story action that adds the deny of `rule`. A deny tightens, so it applies at once.
function blockRule(
  story: StoryEdit["story"],
  rule: string | null,
  world: StoryWorld,
  effect: string
): StoryChange {
  if (rule === null) return refused("Pick one from the list.");

  const entry = restrictionText(rule, []);
  const denied = world.held.restrictions.some(
    (held) => held.rule === rule && held.limits.length === 0
  );
  if (denied) return refused("This bunker blocks it already.");

  const value = rule.slice(rule.indexOf(":") + 1);

  return { kind: "ready", edits: [{ kind: "story", story, value, entry }], effect: [effect] };
}

/// Every rule but `kept` goes, and `kept` is added when the scope lacks it.
function onlyRules(kept: readonly string[], world: StoryWorld, effect: string): StoryChange {
  const held = heldRules(world);
  const add = kept.filter((rule) => !held.includes(rule));
  const remove = [...new Set(held.filter((rule) => !kept.includes(rule)))];
  if (remove.length === 0) return refused("This bunker allows only that already.");

  return {
    kind: "ready",
    edits: [
      ...(add.length === 0 ? [] : [{ kind: "widen", add } satisfies ScopeEdit]),
      { kind: "narrow", remove },
    ],
    effect: [effect],
  };
}

/// A restriction tightens, so the change applies at once, even under a delay, and every other entry
/// stays. It covers the sends that the bunker can make today, at their current major version.
function sendChange(change: SendChange, effect: string[]): StoryChange {
  if (change.problem !== null) return refused(change.problem);

  const blocked = change.blocked.map((action) => action.title);

  return {
    kind: "ready",
    edits: [{ kind: "widen", add: change.add }],
    effect: [
      ...effect,
      "Every other action stays allowed.",
      ...(blocked.length === 0
        ? []
        : [`It blocks these, which cannot take the limit: ${blocked.join(", ")}.`]),
    ],
  };
}

function contactsStory(world: StoryWorld): StoryChange {
  const plan = limitSends({ held: world.held, catalog: world.catalog, limitsFor: contactsLimit });
  const reach =
    world.contacts === 0
      ? "You have no contacts yet. Until you add one, these sends cannot pay anyone."
      : `Each send that this bunker can make today then pays only your contacts (${world.contacts}). A contact that you add counts at once.`;

  return sendChange(plan, [reach]);
}

function limitStory(values: StoryValues, world: StoryWorld): StoryChange {
  const { mint, amount } = values;
  if (!isAddress(mint)) return refused("Pick a token.");
  if (amount === undefined || !/^\d+(\.\d+)?$/.test(amount) || Number(amount) === 0)
    return refused("Type an amount above zero, such as 500.");

  const canonical = amount.includes(".") ? amount.replace(/\.?0+$/, "") : amount;
  const plan = limitSends({
    held: world.held,
    catalog: world.catalog,
    limitsFor: amountLimit(mint, canonical),
  });

  return sendChange(plan, [
    `Each send that this bunker can make today then moves only this token, at most ${canonical} each time.`,
  ]);
}

const SECONDS_PER_HOUR = 3600;
const LONGEST_WINDOW_HOURS = 1_193_046;

/// Base units of `amount` at `decimals`, or `null` for an amount with more decimals or none above 0.
function unitsOf(amount: string | undefined, decimals: number): bigint | null {
  const match = amount === undefined ? null : /^(\d+)(?:\.(\d+))?$/.exec(amount);
  if (match === null) return null;

  const [, whole = "", fraction = ""] = match;
  if (fraction.length > decimals) return null;

  const units = BigInt(whole + fraction.padEnd(decimals, "0"));

  return units > 0n ? units : null;
}

/// The guard steps that a cap change needs: the change, the vault's counter, and the guard itself.
function withGuardTurnedOn(
  change: GuardEdit,
  guard: OwnGuardState,
  world: StoryWorld
): ScopeEdit[] {
  const named = world.scope.guards.some(({ program }) => program === SCOPE_GUARD_PROGRAM);
  const register: GuardEdit = {
    kind: "guard",
    action: "register",
    inputs: {},
    describe: "Start the guard counter of your vault.",
  };

  return [
    change,
    ...(guard.counterExists ? [] : [register]),
    ...(named
      ? []
      : [{ kind: "addGuard", program: SCOPE_GUARD_PROGRAM, config: guard.config } as const]),
  ];
}

function limitOutflowStory(
  values: StoryValues,
  world: StoryWorld,
  guard: OwnGuardState
): StoryChange {
  const token = world.tokens.find(({ mint }) => mint === values.mint);
  if (token === undefined) return refused("Pick a token that this bunker holds.");

  const units = unitsOf(values.amount, token.decimals);
  if (units === null)
    return refused(`Type an amount above zero, with at most ${token.decimals} decimals.`);

  const hours = wholeIn(values.hours, 1, LONGEST_WINDOW_HOURS);
  if (hours === null) return refused("Type a whole number of hours, at least 1.");
  if (token.mint === SOL_MINT && units < MIN_OWN_SOL_CAP_LAMPORTS)
    return refused("Keep at least 0.01 SOL. The guard counts each relay fee as SOL that leaves.");

  const others =
    guard.stored?.unlisted === "refuse"
      ? "Tokens without a cap cannot leave."
      : "Tokens without a cap can still leave without a limit.";
  const change: GuardEdit = {
    kind: "guard",
    action: "limitOutflow",
    inputs: {
      mint: token.mint,
      amount: units.toString(),
      windowSeconds: String(hours * SECONDS_PER_HOUR),
    },
    describe: `Let at most ${values.amount} ${token.symbol} leave every ${hours} hours.`,
  };

  return {
    kind: "ready",
    edits: withGuardTurnedOn(change, guard, world),
    effect: [
      `At most ${values.amount} ${token.symbol} can leave this bunker in any ${hours} hours. The cap refills evenly over that time. ${others}`,
      "The relay fee and the rent of each action count as SOL that leaves.",
    ],
  };
}

function guardStory(story: StoryId, values: StoryValues, world: StoryWorld): StoryChange {
  const { guard } = world;
  if (guard === undefined) return refused("Reading the spending cap…");

  switch (story) {
    case "limitOutflow":
      return limitOutflowStory(values, world, guard);
    case "removeOutflowLimit": {
      const capped = guard.stored?.caps.some(({ mint }) => mint === values.mint) ?? false;
      if (!capped || values.mint === undefined)
        return refused("Pick a token that has a spending cap.");

      return {
        kind: "ready",
        edits: [
          {
            kind: "guard",
            action: "removeOutflowLimit",
            inputs: { mint: values.mint },
            describe: "Remove the cap of this token.",
          },
        ],
        effect: [
          guard.stored?.unlisted === "refuse"
            ? "This token then cannot leave at all, as every token without a cap."
            : "This token can then leave without a limit.",
        ],
      };
    }
    default: {
      const solCapped = guard.stored?.caps.some(({ mint }) => mint === SOL_MINT) ?? false;
      if (!solCapped)
        return refused("Set a spending cap on SOL first. SOL pays the fee of every action.");
      if (guard.stored?.unlisted === "refuse")
        return refused("Every token without a cap is blocked already.");

      return {
        kind: "ready",
        edits: [
          {
            kind: "guard",
            action: "blockUnlistedTokens",
            inputs: {},
            describe: "Block every token without a cap.",
          },
        ],
        effect: ["Only the tokens that have a spending cap can then leave this bunker."],
      };
    }
  }
}

function settingStory(edit: ScopeEdit | null, invalid: string, effect: string): StoryChange {
  return edit === null ? refused(invalid) : { kind: "ready", edits: [edit], effect: [effect] };
}

function minimumAgeEdit(values: StoryValues, world: StoryWorld): ScopeEdit | null {
  const days = wholeIn(values.days, 0, 3650);
  if (days === null || world.slotTime === undefined) return null;

  const seconds = secondsOf(days, 0);
  const builderSlots = slotsOf(seconds, world.slotTime);

  return {
    kind: "setMinimumVersionAge",
    seconds,
    builderSlots,
    shown: `${durationText(seconds)} (${builderSlots} slots for a builder update)`,
  };
}

/// The edits of a story before the shared checks.
function storyEdits(story: StoryId, values: StoryValues, world: StoryWorld): StoryChange {
  switch (story) {
    case "allowPublisher":
      return allowRule(
        "allowPublisher",
        ruleValue(values.publisher, "org"),
        world,
        `Your bunker can then take any action that ${values.publisher?.slice(4) ?? ""} publishes, now or later. Allow only a publisher that you trust.`
      );
    case "onlyPublisher": {
      const rule = ruleValue(values.publisher, "org");

      return rule === null
        ? refused("Pick a publisher from the list.")
        : onlyRules([rule], world, "Your bunker can then take only this publisher's actions.");
    }
    case "allowAction":
      return allowRule(
        "allowAction",
        ruleValue(values.action, "interface"),
        world,
        "Your bunker can then take this action with any provider that its publisher approves, now or later."
      );
    case "allowProvider":
      return allowRule(
        "allowProvider",
        ruleValue(values.provider, "impl"),
        world,
        "Your bunker can then use this version only. When it is updated, allow the new version."
      );
    case "blockAction":
      return blockRule(
        "blockAction",
        ruleValue(values.action, "interface"),
        world,
        "Your bunker then refuses this action with every provider, whichever rule allows it."
      );
    case "blockProvider":
      return blockRule(
        "blockProvider",
        ruleValue(values.provider, "impl"),
        world,
        "Your bunker then refuses this provider at this version, whichever rule allows it."
      );
    case "onlySends":
      return onlySends(world);
    case "sendToContactsOnly":
      return contactsStory(world);
    case "limitSend":
      return limitStory(values, world);
    case "limitOutflow":
    case "removeOutflowLimit":
    case "blockUnlistedTokens":
      return guardStory(story, values, world);
    default:
      return settingEdits(story, values, world);
  }
}

function onlySends(world: StoryWorld): StoryChange {
  const sends = world.catalog.actions.filter((action) => /\/token\.transfer$/.test(action.id));
  const widen = world.catalog.actions.filter((action) =>
    /\/scope\.(widen|narrow)$/.test(action.id)
  );
  const kept = [...sends, ...widen].map((action) => `interface:${action.id}@^${action.major}`);
  if (sends.length === 0) return refused("The registry lists no send action.");

  return onlyRules(
    kept,
    world,
    "Your bunker can then only send tokens, and change what it allows."
  );
}

function settingEdits(story: StoryId, values: StoryValues, world: StoryWorld): StoryChange {
  switch (story) {
    case "waitBeforeAllowingMore": {
      const hours = wholeIn(values.hours, 0, MAX_U16);

      return settingStory(
        hours === null ? null : { kind: "setLoosenDelay", hours },
        "Type a whole number of hours.",
        `Each change that allows more then needs two signatures, ${values.hours ?? ""} hours apart. You can cancel it in between.`
      );
    }
    case "messageLifetime": {
      const minutes = wholeIn(values.minutes, SHORTEST_MINUTES, LONGEST_MINUTES);

      return settingStory(
        minutes === null
          ? null
          : { kind: "setMaxMessageAge", seconds: minutes * SECONDS_PER_MINUTE },
        `Type a whole number of minutes, from ${SHORTEST_MINUTES} to ${LONGEST_MINUTES} (30 days).`,
        "A message that you sign cannot run after this time."
      );
    }
    case "waitForNewVersions":
      return settingStory(
        minimumAgeEdit(values, world),
        world.slotTime === undefined ? "Measuring slot time…" : "Type a whole number of days.",
        "Your bunker keeps using the older version until a new one is this old."
      );
    default:
      return controlEdits(story, values, world);
  }
}

function controlEdits(story: StoryId, values: StoryValues, world: StoryWorld): StoryChange {
  switch (story) {
    case "freeze":
      return settingStory(
        world.scope.lock === "frozen" ? null : { kind: "setLock", lock: "frozen" },
        "This bunker's scope is frozen already.",
        "After this, nothing about what this bunker can do changes again. Only control can still move to another key."
      );
    case "allowLessOnly":
      return settingStory(
        world.scope.lock === "editable" ? { kind: "setLock", lock: "narrowOnly" } : null,
        "This bunker's scope allows less only already.",
        "After this, nobody can allow more for this bunker, not even you."
      );
    case "giveControl":
      return settingStory(
        isAddress(values.controller)
          ? { kind: "setAuthority", authority: values.controller }
          : null,
        "Pick a contact or paste an address.",
        "Only that key can change what this bunker can do after this. This bunker cannot take control back."
      );
    case "follow":
      return settingStory(
        isAddress(values.scope) ? { kind: "follow", follows: values.scope } : null,
        "Paste the address of the scope to follow.",
        "Your bunker can then do only what that scope allows, withdrawals included. Whoever controls it can change it unless it is frozen."
      );
    case "stopFollowing":
      return settingStory(
        world.scope.follows === null ? null : { kind: "follow", follows: null },
        "This bunker follows no other scope.",
        "Your bunker then uses its own scope again."
      );
    default:
      return refused("Pick a story from the list.");
  }
}

/// The change that `story` makes with `values`, after the checks of the lock, the waiting change
/// and the lockout.
export function storyChange(story: StoryId, values: StoryValues, world: StoryWorld): StoryChange {
  const change = storyEdits(story, values, world);
  if (change.kind === "refused") return change;

  const problem = editsProblem(change.edits, world.scope);

  return problem === null ? change : refused(problem);
}

/// The rules that the change adds, without their limits, for the confirmation's rent.
export const addedEntries = (edits: readonly ScopeEdit[]): string[] => entriesAdded(edits);

/// The rules that the change removes, for the confirmation's refund.
export const removedRules = (edits: readonly ScopeEdit[]): string[] =>
  edits.flatMap((edit) => (edit.kind === "narrow" ? edit.remove.map(ruleOfEntry) : []));
