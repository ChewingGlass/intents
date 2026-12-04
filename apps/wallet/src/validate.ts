// What each slot accepts. A slot with a problem keeps the sign button off.

import { isAddress } from "./addresses";
import {
  type Action,
  amountUnit,
  type Contact,
  earnedIn,
  multisigOf,
  offeredStakeTarget,
  proposalOf,
  type Slots,
  spentFrom,
  stakeOf,
  type WalletState,
  withoutVersion,
} from "./data";
import { capitalized, type GenericAction, type GenericField, words } from "./generic";
import { MIN_DELEGATION, reserveFor } from "./positions";
import { providerOf, providersFor, swapTargets } from "./providers";
import { LAUNCH_RENT } from "./pump";
import { balance, roundDown, SOL_RESERVE, SYSTEM_PROGRAM, TOKEN_PROGRAM } from "./tokens";

const PROGRAM_ADDRESSES = new Set([SYSTEM_PROGRAM, TOKEN_PROGRAM]);

export type Problems = Partial<Record<keyof Slots, string>>;

function recipientProblem(recipient: string, book: Contact[], naming: boolean): string | undefined {
  if (recipient === "") return naming ? "Paste an address" : "Pick a contact or paste an address";
  if (naming && book.some((entry) => entry.address === recipient))
    return "That address already has a name";
  if (!naming && book.some((entry) => entry.name === recipient)) return undefined;
  if (!isAddress(recipient)) return "Not a contact or a Solana address";
  if (PROGRAM_ADDRESSES.has(recipient)) return "That is a program. It cannot receive tokens";
  return undefined;
}

/// The most the amount can be, and what holds it. SOL from the vault keeps back rent and fees.
function amountLimit(
  action: Action,
  slots: Slots,
  wallet: WalletState
): { max: number; owner: string } | null {
  const unit = amountUnit(action, slots);
  if (unit === "" || action.id === "createToken" || action.id === "mintToken") return null;
  if (action.id === "withdraw") return { max: earnedIn(wallet, slots.token), owner: "Kamino" };

  const source = spentFrom(action, wallet, slots);
  const held = balance(source.holdings, unit);
  if (unit !== "SOL" || action.id === "propose") return { max: held, owner: source.owner };

  const kept = action.id === "launch" ? SOL_RESERVE + LAUNCH_RENT : SOL_RESERVE;
  return { max: held - kept, owner: "your vault, after rent and fees," };
}

function amountProblem(action: Action, slots: Slots, wallet: WalletState): string | undefined {
  const amount = Number.parseFloat(slots.amount);
  if (!(amount > 0)) return "Enter an amount";

  if (
    action.id === "stake" &&
    offeredStakeTarget(wallet, slots.stakeWith)?.kind === "validator" &&
    amount < MIN_DELEGATION
  ) {
    return `Devnet stakes at least ${MIN_DELEGATION} SOL with a validator`;
  }

  const limit = amountLimit(action, slots, wallet);
  if (limit === null) return undefined;

  const max = Math.max(0, roundDown(limit.max, 4));
  return amount > max ? `${limit.owner} holds ${max} ${amountUnit(action, slots)}` : undefined;
}

/// The tokens the token slot offers. Each action offers only tokens it can act on.
export function tokenOptions(action: Action, slots: Slots, wallet: WalletState): string[] {
  const held = spentFrom(action, wallet, slots).holdings.map((holding) => holding.symbol);

  switch (action.id) {
    case "swap":
      return held.filter((symbol) => swapTargets(symbol, wallet).length > 0);
    case "deposit":
      return held.filter((symbol) => reserveFor(symbol) !== undefined);
    case "withdraw":
      return wallet.earn.map((position) => position.asset);
    case "mintToken":
      return wallet.holdings
        .filter((holding) => wallet.mintable.some((token) => token.mint === holding.mint))
        .map((holding) => holding.symbol);
    default:
      return held;
  }
}

function tokenProblem(action: Action, slots: Slots, wallet: WalletState): string | undefined {
  if (slots.token === "") return "Pick a token";
  return tokenOptions(action, slots, wallet).includes(slots.token)
    ? undefined
    : `You cannot ${action.id} ${slots.token} here`;
}

function toTokenProblem(slots: Slots, wallet: WalletState): string | undefined {
  if (slots.toToken === "") return "Pick a token to receive";
  return swapTargets(slots.token, wallet).includes(slots.toToken)
    ? undefined
    : `Nothing on devnet trades ${slots.token} for ${slots.toToken}`;
}

function providerProblem(action: Action, slots: Slots, wallet: WalletState): string | undefined {
  if (providersFor(action, slots, wallet).length === 0) return undefined;
  return providerOf(action, slots, wallet) === undefined ? "Pick where it runs" : undefined;
}

function symbolProblem(symbol: string, wallet: WalletState): string | undefined {
  if (!/^[A-Z0-9]{2,10}$/.test(symbol)) return "A symbol is 2 to 10 letters or digits";
  if (wallet.holdings.some((holding) => holding.symbol === symbol))
    return `You already hold a token called ${symbol}`;
  return undefined;
}

function proposalProblem(action: Action, slots: Slots, wallet: WalletState): string | undefined {
  const proposal = proposalOf(wallet, slots);
  if (proposal === undefined) return "Pick an open proposal";

  const threshold = multisigOf(wallet, slots)?.threshold ?? 1;
  if (action.id === "approve" && proposal.approvals.includes(wallet.vault))
    return "You already approved it";
  if (action.id === "execute" && proposal.approvals.length < threshold)
    return `It needs ${threshold} approvals first`;
  return undefined;
}

/// The first field of a generic action that is empty or does not parse.
function genericProblem(action: GenericAction, slots: Slots): string | undefined {
  const problem = (field: GenericField): string | undefined => {
    const value = (slots.values[field.name] ?? "").trim();
    if (value === "") return field.optional ? undefined : `Enter ${field.label.toLowerCase()}`;

    switch (field.kind) {
      case "address":
        return isAddress(value) ? undefined : `${field.label} is not a Solana address`;
      case "addresses":
        return value.split(/[\s,]+/).every(isAddress)
          ? undefined
          : `${field.label} lists a non-address`;
      case "amount":
        return /^\d+(\.\d+)?$/.test(value) && Number(value) > 0
          ? undefined
          : `${field.label} is not an amount`;
      case "integer":
        return /^\d+$/.test(value) ? undefined : `${field.label} is not a whole number`;
      case "flag":
        return value === "yes" || value === "no"
          ? undefined
          : `Pick yes or no for ${field.label.toLowerCase()}`;
      case "text":
      case "texts":
        return undefined;
    }
  };

  return action.fields.map(problem).find((found) => found !== undefined);
}

/// The first option that a curated command sets and its interface's input type refuses. An empty
/// address means none.
function optionProblem(action: Action, slots: Slots, wallet: WalletState): string | undefined {
  const definition = wallet.offered?.definitions.get(withoutVersion(action.interface));
  const problem = ([name, value]: [string, string]): string | undefined => {
    const input = definition?.inputs.find((candidate) => candidate.name === name);
    const label = capitalized(words(name));
    if (input?.type === "address") {
      return value === "" || isAddress(value) ? undefined : `${label} is not an address or none`;
    }

    if (typeof input?.type === "string" && /^[ui]\d+$/.test(input.type)) {
      return /^\d+$/.test(value) ? undefined : `${label} is not a whole number`;
    }

    return undefined;
  };

  return Object.entries(slots.values)
    .map(problem)
    .find((found) => found !== undefined);
}

export function problemsOf(action: Action, slots: Slots, wallet: WalletState): Problems {
  if (action.id === "generic") {
    const problem = genericProblem(action, slots);
    return problem === undefined ? {} : { values: problem };
  }

  const needs = (slot: keyof Slots) => action.slots.includes(slot);
  const name = slots.name.trim();

  return Object.fromEntries(
    [
      ["token", needs("token") ? tokenProblem(action, slots, wallet) : undefined],
      ["toToken", needs("toToken") ? toTokenProblem(slots, wallet) : undefined],
      ["provider", needs("provider") ? providerProblem(action, slots, wallet) : undefined],
      ["amount", needs("amount") ? amountProblem(action, slots, wallet) : undefined],
      [
        "stakeWith",
        needs("stakeWith") && offeredStakeTarget(wallet, slots.stakeWith) === undefined
          ? "Pick a validator or a pool"
          : undefined,
      ],
      [
        "recipient",
        needs("recipient")
          ? recipientProblem(slots.recipient, wallet.book, action.id === "contact")
          : undefined,
      ],
      ["proposal", needs("proposal") ? proposalProblem(action, slots, wallet) : undefined],
      [
        "position",
        needs("position") && (stakeOf(wallet, slots)?.status ?? "deactivating") === "deactivating"
          ? "Pick a stake that is not unstaking"
          : undefined,
      ],
      ["label", needs("label") && slots.label.trim() === "" ? "Enter a name" : undefined],
      [
        "name",
        needs("name") && (name === "" || name.length > 32)
          ? "A name is 1 to 32 characters"
          : undefined,
      ],
      ["symbol", needs("symbol") ? symbolProblem(slots.symbol, wallet) : undefined],
      ["values", optionProblem(action, slots, wallet)],
    ].filter(([, problem]) => problem !== undefined)
  ) as Problems;
}
