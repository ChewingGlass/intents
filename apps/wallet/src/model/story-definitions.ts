// The stories that the scope page's box offers, written as interface definitions so that the
// command engine suggests, fills and checks them as it does any action. Each one is a draft of the
// story action that a publisher could publish (`SCOPE_PAGE_DESIGN.md`, section 2). A published
// story action replaces its definition here and its row in `story-edits.ts`.

import type { InterfaceDefinition, InterfaceInput } from "@intents/client/service";

/// The label kinds whose values the page reads from the registry (`Offered.named`).
export const PUBLISHER_KIND = "registry.organization";
export const ACTION_KIND = "registry.interface";
export const PROVIDER_KIND = "registry.implementation";

export type StoryId =
  | "allowPublisher"
  | "onlyPublisher"
  | "allowAction"
  | "allowProvider"
  | "blockAction"
  | "blockProvider"
  | "onlySends"
  | "sendToContactsOnly"
  | "limitSend"
  | "limitOutflow"
  | "removeOutflowLimit"
  | "blockUnlistedTokens"
  | "waitBeforeAllowingMore"
  | "messageLifetime"
  | "waitForNewVersions"
  | "freeze"
  | "allowLessOnly"
  | "giveControl"
  | "follow"
  | "stopFollowing";

export const STORY_PREFIX = "story/";

const text = (name: string, labelKind: string): InterfaceInput => ({
  name,
  type: "string",
  labelKind,
});
const whole = (name: string, type: string): InterfaceInput => ({ name, type });

interface StorySpec {
  display: string;
  inputs: InterfaceInput[];
  keywords: string[];
}

const STORIES: Record<StoryId, StorySpec> = {
  allowPublisher: {
    display: "Allow everything from {inputs.publisher}",
    inputs: [text("publisher", PUBLISHER_KIND)],
    keywords: ["publisher", "organization", "org", "add"],
  },
  onlyPublisher: {
    display: "Only allow actions from {inputs.publisher}",
    inputs: [text("publisher", PUBLISHER_KIND)],
    keywords: ["limit", "restrict", "org", "only"],
  },
  allowAction: {
    display: "Allow any provider of {inputs.action}",
    inputs: [text("action", ACTION_KIND)],
    keywords: ["permit", "enable"],
  },
  allowProvider: {
    display: "Allow just {inputs.provider}",
    inputs: [text("provider", PROVIDER_KIND)],
    keywords: ["provider", "one provider", "only"],
  },
  blockAction: {
    display: "Block {inputs.action}",
    inputs: [text("action", ACTION_KIND)],
    keywords: ["deny", "forbid", "stop", "never"],
  },
  blockProvider: {
    display: "Block provider {inputs.provider}",
    inputs: [text("provider", PROVIDER_KIND)],
    keywords: ["deny provider", "forbid", "never use"],
  },
  onlySends: {
    display: "Only allow sends",
    inputs: [],
    keywords: ["nothing but sends", "restrict", "limit"],
  },
  sendToContactsOnly: {
    display: "Only send to my contacts",
    inputs: [],
    keywords: ["labeled addresses", "known recipients", "contacts", "limit", "recipients"],
  },
  limitSend: {
    display: "Limit each send to {inputs.amount} {inputs.mint}",
    inputs: [
      { name: "amount", type: "u64", display: { amount: { mint: "{inputs.mint}" } } },
      { name: "mint", type: "mint", labelKind: "mint" },
    ],
    keywords: ["limit", "cap", "outflow", "spending", "at most", "maximum"],
  },
  limitOutflow: {
    display: "Let at most {inputs.amount} {inputs.mint} leave every {inputs.hours} hours",
    inputs: [
      { name: "amount", type: "u64", display: { amount: { mint: "{inputs.mint}" } } },
      { name: "mint", type: "mint", labelKind: "mint" },
      whole("hours", "u16"),
    ],
    keywords: ["per day", "daily", "each day", "outflow", "spending cap", "flow out"],
  },
  removeOutflowLimit: {
    display: "Remove my spending cap on {inputs.mint}",
    inputs: [{ name: "mint", type: "mint", labelKind: "mint" }],
    keywords: ["spending cap", "uncap", "outflow"],
  },
  blockUnlistedTokens: {
    display: "Block every token that has no spending cap",
    inputs: [],
    keywords: ["any token", "all tokens", "every token", "other tokens"],
  },
  waitBeforeAllowingMore: {
    display: "Wait {inputs.hours} hours before allowing more",
    inputs: [whole("hours", "u16")],
    keywords: ["delay", "loosening delay", "slow down", "thief"],
  },
  messageLifetime: {
    display: "Let signed messages last {inputs.minutes} minutes",
    inputs: [whole("minutes", "u32")],
    keywords: ["expire", "expiry", "maximum age", "valid"],
  },
  waitForNewVersions: {
    display: "Wait {inputs.days} days before using new versions",
    inputs: [whole("days", "u16")],
    keywords: ["updates", "version age", "delay", "new version"],
  },
  freeze: {
    display: "Freeze this bunker",
    inputs: [],
    keywords: ["lock", "frozen", "nothing can change"],
  },
  allowLessOnly: {
    display: "Only allow less from now on",
    inputs: [],
    keywords: ["lock", "narrow only", "tighten"],
  },
  giveControl: {
    display: "Give control to {inputs.controller}",
    inputs: [{ name: "controller", type: "address" }],
    keywords: ["authority", "transfer control", "hand over", "owner"],
  },
  follow: {
    display: "Follow shared scope {inputs.scope}",
    inputs: [{ name: "scope", type: "address" }],
    keywords: ["company", "family", "shared", "follow"],
  },
  stopFollowing: {
    display: "Stop following",
    inputs: [],
    keywords: ["own scope", "unfollow", "leave"],
  },
};

export const STORY_IDS = Object.keys(STORIES) as StoryId[];

export const storyOf = (id: string): StoryId | null =>
  STORY_IDS.find((story) => `${STORY_PREFIX}${story}` === id) ?? null;

export function storyDefinition(story: StoryId): InterfaceDefinition {
  const { display, inputs, keywords } = STORIES[story];

  return {
    id: `${STORY_PREFIX}${story}`,
    version: "1.0.0",
    inputs,
    outputs: [],
    display,
    keywords,
    postConditions: [],
  };
}

/// The story's sentence with each blank as "…", for the browsable list.
export const storyTitle = (story: StoryId): string =>
  STORIES[story].display.replace(/\{inputs\.\w+\}/g, "…");

/// A goal that the system cannot deliver today, with the reason. The page shows these so that a
/// person learns it, and offers no change for them.
export interface UnavailableStory {
  title: string;
  keywords: string[];
  reason: string;
}

export const UNAVAILABLE_STORIES: readonly UnavailableStory[] = [
  {
    title: "Limit all tokens together",
    keywords: ["total value", "all tokens together", "in dollars"],
    reason:
      "A spending cap names one token at a time, up to 32 tokens. Nothing adds the value of different tokens together.",
  },
  {
    title: "Delay one action before it runs",
    keywords: ["timelock", "time lock", "delay an action", "wait before sending"],
    reason:
      "The spending cap can delay an action (solana.org/guard.delayAction). A delayed action then runs only after a schedule, and this wallet cannot schedule one yet, so the action would never run from here.",
  },
  {
    title: "Delay every action",
    keywords: ["timelock all", "delay all", "delay everything"],
    reason: "Nothing can delay every action. A delay names one action at a time, up to 32.",
  },
  {
    title: "Block one action of a publisher that you allow",
    keywords: ["block", "forbid", "deny", "no lending", "except"],
    reason:
      "A scope says only what it allows. Remove the publisher and allow the actions that you keep, one by one.",
  },
  {
    title: "Require a second key",
    keywords: ["second key", "second device", "two keys", "co-sign", "2fa"],
    reason: "A bunker's scope cannot ask for a second signature.",
  },
  {
    title: "Wait before sending to a new address",
    keywords: ["new address", "new recipient"],
    reason: "Nothing can delay a send by its recipient.",
  },
];

/// The goals that are not possible yet and that `typed` names.
export function unavailableFor(typed: string): UnavailableStory[] {
  const lower = typed.toLowerCase();

  return lower.trim().length < 3
    ? []
    : UNAVAILABLE_STORIES.filter((story) =>
        story.keywords.some((keyword) => lower.includes(keyword))
      );
}
