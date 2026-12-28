// The adapter from a filled story to the scope's primitive edits. A published story action
// replaces its row here (`SCOPE_PAGE_DESIGN.md`, section 2). Every edit goes through the same
// checks as the rest of the page: the lock, the one waiting change, and the lockout.

import { fromBase58 } from "@intents/client/encoding";

import { type CurrentScope, editsProblem, type ScopeEdit } from "@/devnet/scope-edit";
import { durationText, type SlotTime, secondsOf, slotsOf } from "@/devnet/version-age";
import { allowedRows } from "@/model/allowed-rows";
import type { Catalog } from "@/model/publisher-catalog";
import { parseRule, ruleOfEntry } from "@/model/scope-rule";
import {
  amountLimit,
  contactsLimit,
  type HeldEntry,
  limitSends,
  type SendChange,
} from "@/model/send-limits";
import type { StoryId } from "@/model/story-definitions";

export interface StoryWorld {
  scope: CurrentScope;
  entries: readonly HeldEntry[];
  catalog: Catalog;
  contacts: number;
  slotTime: SlotTime | undefined;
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

function allowRule(rule: string | null, world: StoryWorld, effect: string): StoryChange {
  if (rule === null) return refused("Pick one from the list.");
  if (heldRules(world).includes(rule)) return refused("This bunker allows it already.");

  return { kind: "ready", edits: [{ kind: "widen", add: [rule] }], effect: [effect] };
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

const TWO_STEPS =
  "Your bunker waits before it allows more, so this change needs two steps. Allow the new rules first, and remove the wider ones after the wait, in Advanced.";

function sendChange(change: SendChange, world: StoryWorld, effect: string[]): StoryChange {
  if (change.problem !== null) return refused(change.problem);
  if (change.add.length + change.replace.length + change.remove.length === 0)
    return refused("This bunker cannot send now. Allow sending first.");
  if (world.scope.loosenDelayHours > 0 && change.add.length > 0 && change.remove.length > 0)
    return refused(TWO_STEPS);

  const narrows = change.remove.length + change.replace.length > 0;
  const stopped = change.remove.map((rule) => ruleWords(rule, world.catalog));
  const dropped = change.dropped.map((action) => action.title);

  return {
    kind: "ready",
    edits: [
      ...(change.add.length === 0 ? [] : [{ kind: "widen", add: change.add } satisfies ScopeEdit]),
      ...(narrows
        ? [{ kind: "narrow", remove: change.remove, replace: change.replace } satisfies ScopeEdit]
        : []),
    ],
    effect: [
      ...effect,
      ...(stopped.length === 0
        ? []
        : [
            `It stops ${stopped.join(", ")}. Allow the other actions that you need again afterwards.`,
          ]),
      ...(dropped.length === 0
        ? []
        : [`It also stops these, which cannot take the limit: ${dropped.join(", ")}.`]),
    ],
  };
}

/// A rule in the words of its row, such as "Everything from chewing.glass".
const ruleWords = (rule: string, catalog: Catalog): string =>
  allowedRows([rule], catalog)[0]?.title.replace(/^E/, "e") ?? rule;

function contactsStory(world: StoryWorld): StoryChange {
  const plan = limitSends({
    entries: world.entries,
    catalog: world.catalog,
    limitsFor: contactsLimit,
  });
  const reach =
    world.contacts === 0
      ? "You have no contacts yet. Until you add one, this bunker cannot send at all."
      : `This bunker can then send only to your ${world.contacts === 1 ? "1 contact" : `${world.contacts} contacts`}.`;

  return sendChange(plan, world, [reach]);
}

function limitStory(values: StoryValues, world: StoryWorld): StoryChange {
  const { mint, amount } = values;
  if (!isAddress(mint)) return refused("Pick a token.");
  if (amount === undefined || !/^\d+(\.\d+)?$/.test(amount) || Number(amount) === 0)
    return refused("Type an amount above zero, such as 500.");

  const canonical = amount.includes(".") ? amount.replace(/\.?0+$/, "") : amount;
  const plan = limitSends({
    entries: world.entries,
    catalog: world.catalog,
    limitsFor: amountLimit(mint, canonical),
  });

  return sendChange(plan, world, [
    `This bunker can then send only this token, at most ${canonical} each time. No other token can be sent.`,
  ]);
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
        ruleValue(values.action, "interface"),
        world,
        "Your bunker can then take this action with any provider that its publisher approves, now or later."
      );
    case "allowProvider":
      return allowRule(
        ruleValue(values.provider, "impl"),
        world,
        "Your bunker can then use this version only. When it is updated, allow the new version."
      );
    case "onlySends":
      return onlySends(world);
    case "sendToContactsOnly":
      return contactsStory(world);
    case "limitSend":
      return limitStory(values, world);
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
        "This bunker's list is frozen already.",
        "After this, nothing about what this bunker can do changes again. Only control can still move to another key."
      );
    case "allowLessOnly":
      return settingStory(
        world.scope.lock === "editable" ? { kind: "setLock", lock: "narrowOnly" } : null,
        "This bunker's list allows less only already.",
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
        isAddress(values.list) ? { kind: "follow", follows: values.list } : null,
        "Paste the address of the list to follow.",
        "Your bunker can then do only what that list allows, withdrawals included. Whoever controls it can change it unless it is frozen."
      );
    case "stopFollowing":
      return settingStory(
        world.scope.follows === null ? null : { kind: "follow", follows: null },
        "This bunker follows no other list.",
        "Your bunker then uses its own list again."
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
export const addedEntries = (edits: readonly ScopeEdit[]): string[] =>
  edits.flatMap((edit) => (edit.kind === "widen" ? edit.add : []));

/// The rules that the change removes, for the confirmation's refund.
export const removedRules = (edits: readonly ScopeEdit[]): string[] =>
  edits.flatMap((edit) => (edit.kind === "narrow" ? edit.remove.map(ruleOfEntry) : []));
