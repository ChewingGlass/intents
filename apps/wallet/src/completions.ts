// Suggests an action for what the person has typed, filled only with what they typed. Nothing is
// guessed: a slot the words do not name stays empty for the person to pick.

import {
  type Action,
  type ActionId,
  actionOf,
  EMPTY_SLOTS,
  isOffered,
  offeredStakeTargets,
  type Slots,
  sentence,
  type WalletState,
} from "./data";
import { PROVIDERS } from "./providers";
import { TOKENS } from "./tokens";

/// Where the person acts: their own vault, or one multisig they belong to, by its name.
export type Scope = { kind: "wallet" } | { kind: "multisig"; name: string };

export interface Completion {
  id: string;
  label: string;
  action: Action;
  slots: Partial<Slots>;
}

/// The actions each scope offers, in the order the picker and the action cards list them.
export const SCOPE_ACTIONS: Record<Scope["kind"], ActionId[]> = {
  wallet: ["send", "swap", "stake", "deposit", "withdraw", "launch", "mint"],
  multisig: ["propose", "addMember"],
};

/// The words that start each action.
const VERBS: Partial<Record<ActionId, string[]>> = {
  send: ["send", "pay", "transfer", "give"],
  swap: ["swap", "trade", "exchange", "convert", "buy", "sell"],
  stake: ["stake", "delegate"],
  deposit: ["deposit", "earn", "lend", "save"],
  withdraw: ["withdraw", "redeem"],
  launch: ["launch", "create", "pump"],
  mint: ["mint", "collectible", "nft"],
  propose: ["send", "pay", "transfer", "propose"],
  addMember: ["add", "invite", "member"],
};

const titleWords = (action: Action) =>
  action.title
    .toLowerCase()
    .split(/[\s()]+/)
    .filter((word) => word !== "");

/// A generic action starts with any word of its title.
const verbsOf = (action: Action) =>
  action.id === "generic" ? titleWords(action) : (VERBS[action.id] ?? []);

const MIN_PREFIX = 2;
/// Shorter words, such as "to", start too many title words.
const MIN_TITLE_PREFIX = 3;

/// The names that the typed words start, ignoring case, in the order typed. One-letter words match nothing.
function namedInOrder(words: string[], names: string[]): string[] {
  return words
    .filter((word) => word.length >= MIN_PREFIX)
    .flatMap((word) =>
      names
        .filter((name) =>
          name
            .toLowerCase()
            .split(/\s+/)
            .some((part) => part.startsWith(word))
        )
        .slice(0, 1)
    );
}

function named(words: string[], names: string[]): string | undefined {
  return namedInOrder(words, names)[0];
}

/// The slots that `rest`, the words after any verb, name. Every other slot stays empty. "swap 1 sol
/// for usdc" names two tokens, and the second is what the swap receives. After "buy", the first is
/// what it receives.
function fill(words: string[], rest: string[], wallet: WalletState, scope: Scope): Partial<Slots> {
  const multisig =
    scope.kind === "multisig" ? wallet.multisigs.find((m) => m.name === scope.name) : undefined;
  const holdings = multisig?.holdings ?? wallet.holdings;
  const symbols = [
    ...new Set([
      ...holdings.map((h) => h.symbol),
      ...wallet.coins.map((c) => c.symbol),
      ...Object.keys(TOKENS),
    ]),
  ];
  const tokens = namedInOrder(rest, symbols);
  const buying = (words[0] ?? "").length >= MIN_PREFIX && "buy".startsWith(words[0] ?? "");
  const [token, toToken] = buying ? [tokens[1], tokens[0]] : tokens;
  const pairs: [keyof Slots, string | undefined][] = [
    ["amount", rest.find((word) => /^\d+(\.\d+)?$/.test(word))],
    ["token", token],
    ["toToken", toToken],
    [
      "recipient",
      named(
        rest,
        wallet.book.map((entry) => entry.name)
      ),
    ],
    [
      "stakeWith",
      named(
        rest,
        offeredStakeTargets(wallet).map((target) => target.name)
      ),
    ],
    [
      "provider",
      named(rest, [...new Set(Object.values(PROVIDERS).map((provider) => provider.name))]),
    ],
    ["multisig", multisig?.name],
  ];

  return Object.fromEntries(pairs.filter(([, value]) => value !== undefined));
}

/// Completions are keyed by interface, since every generic action has the id "generic".
const keyOf = (action: Action) => `${action.id}:${action.interface}`;

const startsVerb = (action: Action, word: string) =>
  verbsOf(action).some((verb) => verb.startsWith(word));

/// The named slots that the action takes. A provider counts only when it serves this action.
function takenSlots(action: Action, slots: Partial<Slots>): (keyof Slots)[] {
  const takes: readonly (keyof Slots)[] = action.slots;
  const servesProvider = Object.values(PROVIDERS).some(
    (provider) => provider.name === slots.provider && provider.action === action.id
  );

  return (Object.keys(slots) as (keyof Slots)[]).filter(
    (slot) => slot !== "multisig" && takes.includes(slot) && (slot !== "provider" || servesProvider)
  );
}

const namedCount = (slots: Partial<Slots>) =>
  Object.keys(slots).filter((slot) => slot !== "multisig").length;

const titleHolds = (action: Action, words: string[]) =>
  words.some(
    (word) =>
      word.length >= MIN_TITLE_PREFIX &&
      titleWords(action).some((titleWord) => titleWord.startsWith(word))
  );

/// The actions for a query without a verb: those that take every slot it names, or else those that
/// take any of them, and those whose title holds one of its words. "jito" names both a pool and
/// the JitoSOL token, and no action takes both.
function byNouns(actions: Action[], words: string[], slots: Partial<Slots>, scope: Scope) {
  const multisigSlot = scope.kind === "multisig" ? { multisig: scope.name } : {};
  const takesAll = actions.filter(
    (action) => namedCount(slots) > 0 && takenSlots(action, slots).length === namedCount(slots)
  );
  const takers =
    takesAll.length > 0
      ? takesAll
      : actions.filter((action) => takenSlots(action, slots).length > 0);

  return actions
    .filter((action) => takers.includes(action) || titleHolds(action, words))
    .map((action) => ({
      action,
      slots: {
        ...multisigSlot,
        ...Object.fromEntries(takenSlots(action, slots).map((slot) => [slot, slots[slot]])),
      },
    }));
}

/// A query that starts with a verb names an action and then its slots. Any other query, such as
/// "usdc", "jito", "bob" or "registry", lists each action that takes every slot it names, or whose
/// title holds one of its words.
export function complete(query: string, wallet: WalletState, scope: Scope): Completion[] {
  const words = query
    .toLowerCase()
    .trim()
    .split(/\s+/)
    .filter((word) => word !== "");
  const curated = SCOPE_ACTIONS[scope.kind]
    .map(actionOf)
    .filter((action) => isOffered(wallet, action.interface, "interface"));
  const generic = (wallet.offered?.generic ?? []).filter((action) => action.scope === scope.kind);
  const actions: Action[] = [...curated, ...generic];
  const multisigSlot = scope.kind === "multisig" ? { multisig: scope.name } : {};

  if (words.length === 0) {
    return actions.map((action) => ({
      id: `action-${keyOf(action)}`,
      label: action.title,
      action,
      slots: multisigSlot,
    }));
  }

  const first = words[0] ?? "";
  const byVerb = actions.filter((action) => startsVerb(action, first));
  const matches =
    byVerb.length > 0
      ? byVerb.map((action) => ({ action, slots: fill(words, words.slice(1), wallet, scope) }))
      : byNouns(actions, words, fill(words, words, wallet, scope), scope);

  return matches.map(({ action, slots }) => ({
    id: `${keyOf(action)}-${query}`,
    label: sentence(action, { ...EMPTY_SLOTS, ...slots }, wallet),
    action,
    slots,
  }));
}
