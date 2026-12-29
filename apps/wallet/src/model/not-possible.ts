// The goals that no published action delivers yet, each with the reason. The scope page lists them
// and names the ones that a typed text asks for, and offers no change for them.

export interface NotPossible {
  title: string;
  keywords: string[];
  reason: string;
}

export const NOT_POSSIBLE: readonly NotPossible[] = [
  {
    title: "Only send to my contacts, with every send at once",
    keywords: ["every send", "all sends", "only send to my contacts", "send to my contacts"],
    reason:
      "A restriction names one action, and the registry publishes no action that restricts every send at once. Restrict each send by itself, such as: let only contacts receive token.transfer.",
  },
  {
    title: "Limit every send at once",
    keywords: ["limit every send", "limit all sends", "limit each send"],
    reason:
      "A send limit names one action, and some sends take no amount, so they need a block instead. Limit each send by itself, such as: limit each token.transfer to 500 USDC.",
  },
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
    keywords: ["except", "no lending"],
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
export function notPossibleFor(typed: string): NotPossible[] {
  const lower = typed.toLowerCase();

  return lower.trim().length < 3
    ? []
    : NOT_POSSIBLE.filter((goal) => goal.keywords.some((keyword) => lower.includes(keyword)));
}
