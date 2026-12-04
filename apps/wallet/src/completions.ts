// Suggests an action for what the person has typed, filled only with what they typed. Nothing is
// guessed: a slot the words do not name stays empty for the person to pick. A prediction of the
// next word is only shown, and fills nothing until the person accepts it.

import { isAddress } from "./addresses";
import {
  type Action,
  type ActionId,
  actionOf,
  type CuratedAction,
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
  /** Set when the person typed every slot, so the action opens with focus on Sign. */
  focusSign?: boolean;
}

/// The actions each scope offers, in the order the picker and the action cards list them.
export const SCOPE_ACTIONS: Record<Scope["kind"], ActionId[]> = {
  wallet: [
    "send",
    "swap",
    "stake",
    "deposit",
    "withdraw",
    "createToken",
    "mintToken",
    "launch",
    "mint",
  ],
  multisig: ["propose", "addMember"],
};

/// The words that start each action.
const VERBS: Partial<Record<ActionId, string[]>> = {
  send: ["send", "pay", "transfer", "give"],
  swap: ["swap", "trade", "exchange", "convert", "buy", "sell"],
  stake: ["stake", "delegate"],
  deposit: ["deposit", "earn", "lend", "save"],
  withdraw: ["withdraw", "redeem"],
  launch: ["launch", "pump"],
  createToken: ["create", "new", "issue", "token"],
  mintToken: ["mint", "issue"],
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
/// Shorter words, such as "to", start too many title words and provider names.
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

function multisigOf(wallet: WalletState, scope: Scope) {
  return scope.kind === "multisig"
    ? wallet.multisigs.find((m) => m.name === scope.name)
    : undefined;
}

/// The token symbols a sentence can name: what the scope holds first, then every coin and token.
function symbolsFor(wallet: WalletState, scope: Scope): string[] {
  const holdings = multisigOf(wallet, scope)?.holdings ?? wallet.holdings;

  return [
    ...new Set([
      ...holdings.map((h) => h.symbol),
      ...wallet.coins.map((c) => c.symbol),
      ...Object.keys(TOKENS),
    ]),
  ];
}

/// The slots that the typed words after the first `skip` name. Every other slot stays empty.
/// "swap 1 sol for usdc" names two tokens, and the second is what the swap receives. After "buy",
/// the first is what it receives. An address keeps the case it was typed in.
function fill(typed: string[], skip: number, wallet: WalletState, scope: Scope): Partial<Slots> {
  const words = typed.map((word) => word.toLowerCase());
  const rest = words.slice(skip);
  const multisig = multisigOf(wallet, scope);
  const tokens = namedInOrder(rest, symbolsFor(wallet, scope));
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
      ) ?? typed.slice(skip).find(isAddress),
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
      named(
        rest.filter((word) => word.length >= MIN_TITLE_PREFIX),
        [...new Set(Object.values(PROVIDERS).map((provider) => provider.name))]
      ),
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

/// The curated actions that the registry offers. Minting more needs a token whose mint authority is
/// the vault.
const curatedActions = (wallet: WalletState, scope: Scope) =>
  SCOPE_ACTIONS[scope.kind]
    .map(actionOf)
    .filter((action) => isOffered(wallet, action.interface, "interface"))
    .filter((action) => action.id !== "mintToken" || wallet.mintable.length > 0);

/// A query that starts with a verb names an action and then its slots. Any other query, such as
/// "usdc", "jito", "bob" or "registry", lists each action that takes every slot it names, or whose
/// title holds one of its words.
export function complete(query: string, wallet: WalletState, scope: Scope): Completion[] {
  const typed = query
    .trim()
    .split(/\s+/)
    .filter((word) => word !== "");
  const words = typed.map((word) => word.toLowerCase());
  const actions: Action[] = [
    ...curatedActions(wallet, scope),
    ...(wallet.offered?.generic ?? []).filter((action) => action.scope === scope.kind),
  ];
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
      ? byVerb.map((action) => ({ action, slots: fill(typed, 1, wallet, scope) }))
      : byNouns(actions, words, fill(typed, 0, wallet, scope), scope);

  return matches.map(({ action, slots }) => ({
    id: `${keyOf(action)}-${query}`,
    label: sentence(action, { ...EMPTY_SLOTS, ...slots }, wallet),
    action,
    slots,
  }));
}

// Prediction: the rest of the word the person is typing, from what the action's sentence expects
// at that position. The picker shows it after the caret, and Tab accepts it.

/// What the picker shows after the caret: `text`, which Tab accepts, then `hint`, which names the
/// kind of word that comes next when no word is predicted.
export interface Prediction {
  text: string;
  hint: string;
}

type TypedSlot = "amount" | "token" | "toToken" | "recipient" | "stakeWith" | "provider";

type Step = { kind: "word"; words: string[] } | { kind: "slot"; slot: TypedSlot };

const word = (...words: string[]): Step => ({ kind: "word", words });
const slot = (name: TypedSlot): Step => ({ kind: "slot", slot: name });

const PAYMENT: Step[] = [slot("amount"), slot("token"), word("to"), slot("recipient")];

/// The order in which a typed sentence names each action's slots after its verb. A launch and a
/// mint take free text, so they have no typed sentence.
const GRAMMAR: Partial<Record<ActionId, Step[]>> = {
  send: PAYMENT,
  propose: PAYMENT,
  swap: [
    slot("amount"),
    slot("token"),
    word("for", "to", "into"),
    slot("toToken"),
    word("on"),
    slot("provider"),
  ],
  stake: [slot("amount"), word("sol"), word("with"), slot("stakeWith")],
  deposit: [slot("amount"), slot("token"), word("with", "on"), slot("provider")],
  withdraw: [slot("amount"), slot("token"), word("from"), slot("provider")],
  addMember: [slot("recipient")],
  mintToken: PAYMENT,
};

const SLOT_HINTS: Record<TypedSlot, string> = {
  amount: "amount",
  token: "token",
  toToken: "token",
  recipient: "contact or address",
  stakeWith: "validator or pool",
  provider: "provider",
};

/// The words a slot accepts, in the order the prediction offers them. An amount is any number.
function slotChoices(name: TypedSlot, action: Action, wallet: WalletState, scope: Scope): string[] {
  switch (name) {
    case "amount":
      return [];
    case "token":
    case "toToken":
      return symbolsFor(wallet, scope);
    case "recipient":
      return wallet.book.map((entry) => entry.name);
    case "stakeWith":
      return offeredStakeTargets(wallet).map((target) => target.name);
    case "provider":
      return [
        ...new Set(
          Object.values(PROVIDERS)
            .filter((provider) => provider.action === action.id)
            .map((provider) => provider.name)
        ),
      ];
  }
}

type Choices = (step: Step) => string[];

/// The length of the step that `rest` starts with, ending at a space or at the end, or null. The
/// longest choice wins, so "Kamino Lend" is one provider.
function matchedLength(rest: string, step: Step, choices: Choices): number | null {
  const lower = rest.toLowerCase();
  const firstWord = rest.split(/\s/)[0] ?? "";
  const ends = (length: number) => length === rest.length || /\s/.test(rest[length] ?? "");

  if (step.kind === "slot" && step.slot === "amount") {
    const number = /^\d+(\.\d+)?/.exec(rest)?.[0];
    return number !== undefined && ends(number.length) ? number.length : null;
  }

  if (step.kind === "slot" && step.slot === "recipient" && isAddress(firstWord)) {
    return firstWord.length;
  }

  const lengths = choices(step)
    .filter((choice) => lower.startsWith(choice.toLowerCase()) && ends(choice.length))
    .map((choice) => choice.length);
  return lengths.length === 0 ? null : Math.max(...lengths);
}

/// Where a typed sentence stops: the next step it expects, the unmatched word being typed, and
/// whether a space follows the last match.
interface Walked {
  next: number;
  partial: string;
  spaced: boolean;
}

/// Matches `text` against `steps` from `from`. A word that matches no later step is skipped, so
/// "stake 1 sol with" and "send usdc to" still find their place.
function walk(text: string, steps: Step[], from: number, choices: Choices): Walked {
  const rest = text.trimStart();
  if (rest === "") return { next: from, partial: "", spaced: text !== "" };

  const hit = steps
    .map((step, index) => ({ index, length: matchedLength(rest, step, choices) }))
    .find(({ index, length }) => index >= from && length !== null);
  if (hit !== undefined && hit.length !== null) {
    return walk(rest.slice(hit.length), steps, hit.index + 1, choices);
  }

  const space = rest.search(/\s/);
  return space === -1
    ? { next: from, partial: rest, spaced: false }
    : walk(rest.slice(space), steps, from, choices);
}

/// The rest of the first choice that `partial` starts, among `choices` in order.
function suffixOf(partial: string, choices: string[]): string | undefined {
  const lower = partial.toLowerCase();
  const choice = choices.find(
    (candidate) => candidate.length > partial.length && candidate.toLowerCase().startsWith(lower)
  );
  return choice?.slice(partial.length);
}

/// What comes after a walked sentence: the rest of a partial word, the fixed words that follow,
/// the first choice for an empty slot, or else the slot's hint.
function predictAfter(walked: Walked, steps: Step[], choices: Choices): Prediction | null {
  if (walked.partial !== "") {
    const suffix = suffixOf(walked.partial, steps.slice(walked.next).flatMap(choices));
    return suffix === undefined ? null : { text: suffix, hint: "" };
  }

  const step = steps[walked.next];
  if (step === undefined) return null;

  const space = walked.spaced ? "" : " ";
  if (step.kind === "word") {
    const run = steps.slice(walked.next);
    const slotAt = run.findIndex((next) => next.kind === "slot");
    const words = (slotAt === -1 ? run : run.slice(0, slotAt)).flatMap((next) =>
      next.kind === "word" ? next.words.slice(0, 1) : []
    );
    return { text: `${space}${words.join(" ")} `, hint: "" };
  }

  const first = choices(step)[0];
  return first === undefined
    ? { text: space, hint: SLOT_HINTS[step.slot] }
    : { text: `${space}${first}`, hint: "" };
}

const verbStep = (action: Action): Step => word(...verbsOf(action));

const wordsOf: Choices = (step) => (step.kind === "word" ? step.words : []);

/// The action whose verb the query starts with, as a whole word, among the curated actions.
function typedAction(query: string, wallet: WalletState, scope: Scope): CuratedAction | undefined {
  const lead = query.trimStart();
  return curatedActions(wallet, scope).find(
    (action) => matchedLength(lead, verbStep(action), wordsOf) !== null
  );
}

/// Whether the query is a typed sentence for `action`: its verb, then the slots its grammar names.
export function isTypedSentence(query: string, action: Action): boolean {
  if (action.id === "generic" || GRAMMAR[action.id] === undefined) return false;

  const lead = query.trimStart();
  return matchedLength(lead, verbStep(action), wordsOf) !== null;
}

/// The words that can follow a query that names no verb: every token, contact, pool and provider.
function nounChoices(wallet: WalletState, scope: Scope): string[] {
  return [
    ...symbolsFor(wallet, scope),
    ...wallet.book.map((entry) => entry.name),
    ...offeredStakeTargets(wallet).map((target) => target.name),
    ...new Set(Object.values(PROVIDERS).map((provider) => provider.name)),
  ];
}

/// The rest of the typed sentence for `action`, by its grammar.
function predictSentence(
  query: string,
  action: CuratedAction,
  wallet: WalletState,
  scope: Scope
): Prediction | null {
  const grammar = GRAMMAR[action.id];
  if (grammar === undefined) return null;

  const steps = [verbStep(action), ...grammar];
  const choices: Choices = (step) =>
    step.kind === "word" ? step.words : slotChoices(step.slot, action, wallet, scope);
  return predictAfter(walk(query, steps, 0, choices), steps, choices);
}

function lastWordPrediction(partial: string, choices: string[]): Prediction | null {
  const suffix = suffixOf(partial, choices);
  return suffix === undefined ? null : { text: suffix, hint: "" };
}

/// A query without a verb completes its last word as a verb, when it is the first word, or as a
/// token, contact, pool or provider.
function predictUncased(query: string, wallet: WalletState, scope: Scope): Prediction | null {
  const action = typedAction(query, wallet, scope);
  if (action !== undefined) return predictSentence(query, action, wallet, scope);

  const words = query.trim().split(/\s+/);
  const last = words.at(-1) ?? "";
  if (/\s$/.test(query) || last === "") return null;

  const verbs = words.length === 1 ? curatedActions(wallet, scope).flatMap(verbsOf) : [];
  return lastWordPrediction(last, [...verbs, ...nounChoices(wallet, scope)]);
}

/// The prediction for a query with the caret at its end. A verb picks the action, and the action's
/// grammar says what each later word can be. The prediction is lowercase unless the query holds a
/// capital letter.
export function predict(query: string, wallet: WalletState, scope: Scope): Prediction | null {
  if (query.trim() === "") return null;

  const prediction = predictUncased(query, wallet, scope);
  const lowercase = query === query.toLowerCase();
  return prediction !== null && lowercase
    ? { ...prediction, text: prediction.text.toLowerCase() }
    : prediction;
}
