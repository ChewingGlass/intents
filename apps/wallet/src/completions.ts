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

/// A generic action starts with any word of its title.
function verbsOf(action: Action): string[] {
  if (action.id === "generic")
    return action.title
      .toLowerCase()
      .split(/[\s()]+/)
      .filter((word) => word !== "");

  return VERBS[action.id] ?? [];
}

const MIN_PREFIX = 2;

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

/// The slots that the typed words name. Every other slot stays empty. "swap 1 sol for usdc" names
/// two tokens, and the second is what the swap receives. After "buy", the first is what it receives.
function fill(words: string[], wallet: WalletState, scope: Scope): Partial<Slots> {
  const multisig =
    scope.kind === "multisig" ? wallet.multisigs.find((m) => m.name === scope.name) : undefined;
  const holdings = multisig?.holdings ?? wallet.holdings;
  const rest = words.slice(1);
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
      id: `action-${action.id}`,
      label: action.title,
      action,
      slots: multisigSlot,
    }));
  }

  return actions
    .filter((action) => verbsOf(action).some((verb) => verb.startsWith(words[0] ?? "")))
    .map((action) => {
      const slots = fill(words, wallet, scope);
      return {
        id: `${action.id}-${query}`,
        label: sentence(action, { ...EMPTY_SLOTS, ...slots }, wallet),
        action,
        slots,
      };
    });
}
