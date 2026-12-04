// The values a slot accepts, as the command names them. Each choice has a key, which a suggestion
// inserts as one word, and the other names that the parser also accepts, such as a full provider
// name or a vote address. Matching reads every value of the slot's type, so a token the vault does
// not hold still reads as a token, and the problems under the box then say why it cannot be used.

import { isAddress, short } from "@/addresses";
import {
  type Action,
  earnedIn,
  offeredStakeTargets,
  type Slots,
  spentFrom,
  summary,
  type WalletState,
} from "@/data";
import { PROVIDERS, providersFor, swapTargets } from "@/providers";
import { balance, formatAmount, TOKENS } from "@/tokens";
import { tokenOptions } from "@/validate";
import type { Scope, SlotStep } from "./grammar";

export interface Choice {
  /** The slot's value once chosen. */
  value: string;
  /** The word a suggestion inserts. */
  key: string;
  /** Other words and phrases that name it. A phrase may span several words. */
  names: string[];
  label: string;
  detail: string;
  /** Set when the key's case matters, as an address's does. */
  exact?: boolean;
  /** The address that a generic action's input takes for this choice. */
  address?: string;
}

/// What a slot's choices depend on: the action, the slots so far, the wallet and the scope.
export interface Context {
  action: Action;
  slots: Slots;
  wallet: WalletState;
  scope: Scope;
}

/// `match` lists every value of the slot's type. `suggest` lists only what the action can use.
export type Purpose = "match" | "suggest";

export const slug = (name: string) => name.toLowerCase().replace(/\s+/g, "-");

/// "Validator <vote>" as "Validator vgcD…nWjG". Devnet names no validator.
export function validatorLabel(name: string): string {
  const [first, vote] = name.split(" ");
  return first === "Validator" && vote !== undefined && isAddress(vote)
    ? `Validator ${short(vote)}`
    : name;
}

function multisigIn(context: Context) {
  const { scope, wallet } = context;
  return scope.kind === "multisig"
    ? wallet.multisigs.find((m) => m.name === scope.name)
    : undefined;
}

function allSymbols(context: Context): string[] {
  const { wallet } = context;
  return [
    ...new Set([
      ...(multisigIn(context)?.holdings ?? []).map((holding) => holding.symbol),
      ...wallet.holdings.map((holding) => holding.symbol),
      ...wallet.coins.map((coin) => coin.symbol),
      ...Object.keys(TOKENS),
    ]),
  ];
}

function tokenChoices(context: Context, receive: boolean, purpose: Purpose): Choice[] {
  const { action, slots, wallet } = context;
  const suggested = receive
    ? slots.token === ""
      ? allSymbols(context)
      : swapTargets(slots.token, wallet)
    : tokenOptions(action, slots, wallet);
  const symbols = purpose === "match" ? allSymbols(context) : suggested;
  const held = spentFrom(action, wallet, slots).holdings;
  const mints = new Map(
    [...Object.values(TOKENS), ...wallet.coins, ...held].map((token) => [token.symbol, token.mint])
  );
  const detail = (symbol: string) =>
    action.id === "withdraw" && !receive
      ? `${formatAmount(earnedIn(wallet, symbol))} lent`
      : `${formatAmount(balance(held, symbol))} held`;

  return symbols.map((symbol) => ({
    value: symbol,
    key: symbol,
    names: [],
    label: symbol,
    detail: detail(symbol),
    address: mints.get(symbol),
  }));
}

function recipientChoices(context: Context): Choice[] {
  return context.wallet.book.map((entry) => ({
    value: entry.name,
    key: entry.name,
    names: [entry.address],
    label: entry.name,
    detail: short(entry.address),
    address: entry.address,
  }));
}

function stakeTargetChoices(context: Context): Choice[] {
  return offeredStakeTargets(context.wallet).map((target) =>
    target.kind === "pool"
      ? {
          value: target.name,
          key: slug(target.name),
          names: [target.name],
          label: target.name,
          detail: `pool, pays ${target.token}`,
        }
      : {
          value: target.name,
          key: target.vote,
          exact: true,
          names: [target.name],
          label: validatorLabel(target.name),
          detail: `validator, ${target.commission}% commission`,
        }
  );
}

/// The providers that serve the action. Suggestions keep those that fit the slots so far, when
/// any do.
function providerChoices(context: Context, purpose: Purpose): Choice[] {
  const { action, slots, wallet } = context;
  const fitting = providersFor(action, slots, wallet);
  const all = Object.values(PROVIDERS).filter((provider) => provider.action === action.id);
  const providers = purpose === "suggest" && fitting.length > 0 ? fitting : all;
  const byName = [...new Map(providers.map((provider) => [provider.name, provider])).values()];

  return byName.map((provider) => ({
    value: provider.name,
    key: slug(provider.name),
    names: [provider.name],
    label: provider.name,
    detail: (provider.implementation.split("/")[1] ?? "").split("@")[0] ?? "",
  }));
}

function positionChoices(context: Context, purpose: Purpose): Choice[] {
  return context.wallet.stakes
    .filter((stake) => purpose === "match" || stake.status !== "deactivating")
    .map((stake) => ({
      value: stake.id,
      key: stake.id,
      exact: true,
      names: [],
      label: `${formatAmount(stake.amount)} SOL with ${validatorLabel(stake.validator)}`,
      detail: stake.status,
    }));
}

function proposalChoices(context: Context): Choice[] {
  const multisig = multisigIn(context);

  return (multisig?.proposals ?? []).map((proposal) => ({
    value: String(proposal.index),
    key: `#${proposal.index}`,
    names: [String(proposal.index)],
    label: `#${proposal.index} ${summary(proposal, context.wallet)}`,
    detail: `${proposal.approvals.length} of ${multisig?.threshold ?? 1} approvals`,
  }));
}

const FLAGS: Choice[] = ["yes", "no"].map((answer) => ({
  value: answer,
  key: answer,
  names: [],
  label: answer,
  detail: "",
}));

/// The choices for a slot. An amount and free text have none.
export function choicesFor(step: SlotStep, context: Context, purpose: Purpose): Choice[] {
  switch (step.holds) {
    case "token":
      return tokenChoices(
        context,
        "page" in step.target && step.target.page === "toToken",
        purpose
      );
    case "recipient":
      return recipientChoices(context);
    case "stakeWith":
      return stakeTargetChoices(context);
    case "provider":
      return providerChoices(context, purpose);
    case "position":
      return positionChoices(context, purpose);
    case "proposal":
      return proposalChoices(context);
    case "flag":
      return FLAGS;
    case "amount":
    case "name":
    case "symbol":
    case "text":
    case "integer":
    case "list":
      return [];
  }
}
